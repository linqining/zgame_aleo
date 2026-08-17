//! Public HTTP boundary for the Aleo-native game service.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    net::SocketAddr,
    path::{Path as StdPath, PathBuf},
    str::FromStr,
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aleo_coordinator::{
    ActorAuthorization, AleoExecutionSigner, AleoRpc, AuthorityPolicy, DeploymentRegistry,
    EffectKind, FinalityPolicy, RelationKind, RelationProver,
};
use aleo_deployment::{AuthenticatedDeploymentRegistry, PRODUCT_RELATIONS, relation_specs};
use aleo_finality::{AleoExecutionStatus, ExpectedAleoHead};
use aleo_game::{
    BettingAction, BettingTableState, PreparedBettingAction, PreparedNextHand, RevealTableState,
    ShowdownReadyTableState, TerminalTableState,
};
use aleo_prover::{NativeRelationProver, relation_label};
use aleo_runtime::{
    ExplorerAleoRpc, LeoCliExecutionSigner, SnarkVmActorAuthorizationVerifier,
    actor_authorization_message, verify_actor_authorization,
};
use aleo_service::auth::{
    AleoNetwork, AuthError, ChallengeResponse, SessionClaims, SessionRequest, SessionResponse,
    WalletAuth, canonical_wallet_signature,
};
use aleo_service::{
    CoordinatorService, betting_action_statement, build_betting_action_admission,
    build_next_hand_admission, build_reveal_complete_admission, build_showdown_ready_admission,
    build_showdown_terminal_admission,
};
use aleo_varuna::incremental_state::hash_rules_native;
use aleo_varuna::{
    BettingGlobal, BettingLifecycle, BettingRules, FeeConfig, MAX_SEATS, NativeField,
    RoundOverlayState, SeatOpening, deck_opening_root_native, hash_fee_config_native,
    round_deal_schedule_root_native,
};
use axum::{
    Json, Router,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use borsh::{BorshDeserialize, BorshSerialize};
use rand::{RngCore, rngs::OsRng, seq::SliceRandom};
use serde::{Deserialize, Serialize};
use sha2::{Digest as ShaDigest, Sha256};
use snarkvm_console::{
    account::{Address, PrivateKey},
    network::{MainnetV0, Network, TestnetV0},
    prelude::{FromBytes, ToBytes, ToField},
};
use tokio::sync::broadcast;
use tower_http::cors::{AllowOrigin, CorsLayer};

mod server_holdem;

/// A Testnet action can spend minutes proving and waiting for inclusion.
/// Ten blocks causes otherwise valid actions to expire before their execution
/// transaction is accepted.
const DEFAULT_BETTING_TIMEOUT_BLOCKS: u32 = 600;
const DEFAULT_REVEAL_TIMEOUT_BLOCKS: u32 = 900;

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("missing required environment variable {0}")]
    MissingEnv(&'static str),
    #[error("invalid bind address: {0}")]
    BindAddress(String),
    #[error("invalid allowed browser origin: {0}")]
    AllowedOrigin(String),
    #[error("ALEO_NETWORK must be testnet, mainnet, or mock; received {0}")]
    InvalidNetwork(String),
    #[error("invalid wallet authentication configuration: {0}")]
    Auth(#[from] AuthError),
    #[error("invalid proving configuration: {0}")]
    ProvingConfig(String),
    #[error("authenticated deployment: {0}")]
    Deployment(String),
    #[error("proving worker: {0}")]
    Prover(String),
    #[error("durable Aleo game state: {0}")]
    GameStore(String),
    #[error("coordinator: {0}")]
    Coordinator(String),
    #[error("server I/O: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Clone)]
pub struct ServerConfig {
    pub bind_addr: SocketAddr,
    pub network: AleoNetwork,
    pub audience: String,
    pub allowed_origin: String,
    pub session_secret: Vec<u8>,
    pub rpc_url: String,
    pub inclusion_observer_rpc_url: Option<String>,
    pub minimum_confirmations: u32,
    pub betting_timeout_blocks: u32,
    pub reveal_timeout_blocks: u32,
    /// Wall-clock timeout used only by the off-chain server gameplay mode.
    pub server_turn_timeout_seconds: u64,
    /// `server` keeps betting and street transitions off-chain. `proof`
    /// preserves the original Aleo-native proving pipeline.
    pub gameplay_mode: GameplayMode,
    pub proving: Option<ProvingConfig>,
    /// Executor used for the one settlement receipt emitted by server mode.
    /// It is deliberately independent from the proof worker configuration.
    pub settlement_execution: Option<ExecutionConfig>,
    pub settlement_program: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameplayMode {
    Server,
    Proof,
}

#[derive(Clone)]
pub struct ProvingConfig {
    pub data_dir: PathBuf,
    pub manifest_path: PathBuf,
    pub keys_dir: PathBuf,
    pub deployment_digest: [u8; 32],
    pub relations: Vec<RelationKind>,
    pub poll_interval: Duration,
    pub retry_base_seconds: u64,
    pub retry_max_seconds: u64,
    pub inclusion_observer_rpc_url: Option<String>,
    pub execution: Option<ExecutionConfig>,
}

#[derive(Clone)]
pub struct ExecutionConfig {
    pub leo_bin: PathBuf,
    pub private_key: String,
    pub rpc_url: String,
    pub minimum_confirmations: u32,
    pub poll_interval: Duration,
    pub priority_fee_microcredits: u64,
}

impl ServerConfig {
    pub fn from_env() -> Result<Self, ServerError> {
        let bind_addr = std::env::var("ZGAME_ALEO_BIND_ADDR")
            .unwrap_or_else(|_| "127.0.0.1:9011".into())
            .parse::<SocketAddr>()
            .map_err(|error| ServerError::BindAddress(error.to_string()))?;
        let network = match std::env::var("ALEO_NETWORK")
            .unwrap_or_else(|_| "testnet".into())
            .to_ascii_lowercase()
            .as_str()
        {
            "testnet" => AleoNetwork::Testnet,
            "mainnet" => AleoNetwork::Mainnet,
            "mock" => AleoNetwork::Mock,
            value => return Err(ServerError::InvalidNetwork(value.into())),
        };
        let audience = std::env::var("ZGAME_ALEO_AUDIENCE")
            .map_err(|_| ServerError::MissingEnv("ZGAME_ALEO_AUDIENCE"))?;
        let allowed_origin =
            std::env::var("ZGAME_ALEO_ALLOWED_ORIGIN").unwrap_or_else(|_| audience.clone());
        let session_secret = hex::decode(
            std::env::var("ZGAME_ALEO_SESSION_SECRET")
                .map_err(|_| ServerError::MissingEnv("ZGAME_ALEO_SESSION_SECRET"))?,
        )
        .map_err(|_| AuthError::WeakSecret)?;
        let rpc_url = std::env::var("ZGAME_ALEO_RPC_URL")
            .unwrap_or_else(|_| "https://api.explorer.provable.com/v1".into());
        let inclusion_observer_rpc_url = std::env::var("ZGAME_ALEO_INCLUSION_OBSERVER_RPC_URL")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let minimum_confirmations =
            u32::try_from(parse_positive_env("ZGAME_ALEO_MIN_CONFIRMATIONS", 2)?).map_err(
                |_| ServerError::ProvingConfig("ZGAME_ALEO_MIN_CONFIRMATIONS exceeds u32".into()),
            )?;
        let betting_timeout_blocks = parse_timeout_blocks_env(
            "ZGAME_ALEO_BETTING_TIMEOUT_BLOCKS",
            DEFAULT_BETTING_TIMEOUT_BLOCKS,
        )?;
        let reveal_timeout_blocks = parse_timeout_blocks_env(
            "ZGAME_ALEO_REVEAL_TIMEOUT_BLOCKS",
            DEFAULT_REVEAL_TIMEOUT_BLOCKS,
        )?;
        let server_turn_timeout_seconds =
            parse_positive_env("ZGAME_ALEO_SERVER_TURN_TIMEOUT_SECONDS", 20)?;
        let gameplay_mode = match std::env::var("ZGAME_ALEO_GAMEPLAY_MODE")
            .unwrap_or_else(|_| "server".into())
            .to_ascii_lowercase()
            .as_str()
        {
            "server" | "offchain" => GameplayMode::Server,
            "proof" | "aleo" => GameplayMode::Proof,
            value => {
                return Err(ServerError::ProvingConfig(format!(
                    "ZGAME_ALEO_GAMEPLAY_MODE must be server or proof; received {value}"
                )));
            }
        };
        let proving = ProvingConfig::from_env(
            &rpc_url,
            inclusion_observer_rpc_url.clone(),
            minimum_confirmations,
            gameplay_mode == GameplayMode::Proof,
        )?;
        let standalone_execution = standalone_execution_config(&rpc_url, minimum_confirmations)?;
        let settlement_execution = proving
            .as_ref()
            .and_then(|value| value.execution.clone())
            .or(standalone_execution);
        let settlement_program = std::env::var("ZGAME_ALEO_SETTLEMENT_PROGRAM")
            .unwrap_or_else(|_| "zgame_poker_settlement_v1.aleo".into());
        Ok(Self {
            bind_addr,
            network,
            audience,
            allowed_origin,
            session_secret,
            rpc_url,
            inclusion_observer_rpc_url,
            minimum_confirmations,
            betting_timeout_blocks,
            reveal_timeout_blocks,
            server_turn_timeout_seconds,
            gameplay_mode,
            proving,
            settlement_execution,
            settlement_program,
        })
    }
}

fn standalone_execution_config(
    rpc_url: &str,
    minimum_confirmations: u32,
) -> Result<Option<ExecutionConfig>, ServerError> {
    let private_key = std::env::var("ZGAME_ALEO_SETTLEMENT_PRIVATE_KEY")
        .ok()
        .or_else(|| std::env::var("ZGAME_ALEO_EXECUTOR_PRIVATE_KEY").ok())
        .filter(|value| !value.trim().is_empty());
    let Some(private_key) = private_key else {
        return Ok(None);
    };
    Ok(Some(ExecutionConfig {
        leo_bin: PathBuf::from(
            std::env::var_os("ZGAME_ALEO_LEO_BIN").unwrap_or_else(|| "leo".into()),
        ),
        private_key,
        rpc_url: rpc_url.to_owned(),
        minimum_confirmations,
        poll_interval: Duration::from_millis(parse_positive_env(
            "ZGAME_ALEO_SETTLEMENT_POLL_MS",
            1_000,
        )?),
        priority_fee_microcredits: parse_nonnegative_env(
            "ZGAME_ALEO_SETTLEMENT_PRIORITY_FEE_MICROCREDITS",
            0,
        )?,
    }))
}

impl ProvingConfig {
    fn from_env(
        rpc_url: &str,
        inclusion_observer_rpc_url: Option<String>,
        minimum_confirmations: u32,
        require_manifest: bool,
    ) -> Result<Option<Self>, ServerError> {
        // Server gameplay never starts a proving runtime. Keep the proof
        // deployment surface completely out of this mode, even when an old
        // host environment still contains a manifest or key-directory
        // setting from the former proof backend.
        if !require_manifest {
            return Ok(None);
        }
        let manifest = std::env::var_os("ZGAME_ALEO_DEPLOYMENT_MANIFEST");
        let related = [
            "ZGAME_ALEO_DATA_DIR",
            "ZGAME_ALEO_KEYS_DIR",
            "ZGAME_ALEO_DEPLOYMENT_DIGEST",
            "ZGAME_ALEO_PROVER_RELATIONS",
            "ZGAME_ALEO_PROVER_POLL_MS",
            "ZGAME_ALEO_PROVER_RETRY_BASE_SECONDS",
            "ZGAME_ALEO_PROVER_RETRY_MAX_SECONDS",
            "ZGAME_ALEO_EXECUTOR_PRIVATE_KEY",
            "ZGAME_ALEO_LEO_BIN",
            "ZGAME_ALEO_SUBMISSION_POLL_MS",
            "ZGAME_ALEO_PRIORITY_FEE_MICROCREDITS",
        ];
        if manifest.is_none() {
            if require_manifest
                && let Some(name) = related.iter().find(|name| std::env::var_os(name).is_some())
            {
                return Err(ServerError::ProvingConfig(format!(
                    "ZGAME_ALEO_DEPLOYMENT_MANIFEST is required when {name} is set"
                )));
            }
            return Ok(None);
        }
        let required = |name: &'static str| {
            std::env::var_os(name)
                .map(PathBuf::from)
                .ok_or(ServerError::MissingEnv(name))
        };
        let digest_hex = std::env::var("ZGAME_ALEO_DEPLOYMENT_DIGEST")
            .map_err(|_| ServerError::MissingEnv("ZGAME_ALEO_DEPLOYMENT_DIGEST"))?;
        let deployment_digest: [u8; 32] = hex::decode(&digest_hex)
            .map_err(|_| {
                ServerError::ProvingConfig(
                    "ZGAME_ALEO_DEPLOYMENT_DIGEST must be 64 hexadecimal characters".into(),
                )
            })?
            .try_into()
            .map_err(|_| {
                ServerError::ProvingConfig("ZGAME_ALEO_DEPLOYMENT_DIGEST must be 32 bytes".into())
            })?;
        let relation_list = std::env::var("ZGAME_ALEO_PROVER_RELATIONS")
            .map_err(|_| ServerError::MissingEnv("ZGAME_ALEO_PROVER_RELATIONS"))?;
        let mut relations = Vec::new();
        for value in relation_list
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            let relation = parse_relation(value).ok_or_else(|| {
                ServerError::ProvingConfig(format!("unsupported proving relation {value}"))
            })?;
            if relation_label(relation).is_err() {
                return Err(ServerError::ProvingConfig(format!(
                    "relation {value} has no zgame_aleo worker implementation"
                )));
            }
            if !relations.contains(&relation) {
                relations.push(relation);
            }
        }
        if relations.is_empty() {
            return Err(ServerError::ProvingConfig(
                "ZGAME_ALEO_PROVER_RELATIONS must contain at least one relation".into(),
            ));
        }
        let poll_millis = parse_positive_env("ZGAME_ALEO_PROVER_POLL_MS", 250)?;
        let retry_base_seconds = parse_positive_env("ZGAME_ALEO_PROVER_RETRY_BASE_SECONDS", 2)?;
        let retry_max_seconds = parse_positive_env("ZGAME_ALEO_PROVER_RETRY_MAX_SECONDS", 60)?;
        if retry_max_seconds < retry_base_seconds {
            return Err(ServerError::ProvingConfig(
                "prover retry maximum must be at least the retry base".into(),
            ));
        }
        let executor_key = std::env::var("ZGAME_ALEO_EXECUTOR_PRIVATE_KEY")
            .ok()
            .filter(|value| !value.trim().is_empty());
        let executor_related = [
            "ZGAME_ALEO_LEO_BIN",
            "ZGAME_ALEO_SUBMISSION_POLL_MS",
            "ZGAME_ALEO_PRIORITY_FEE_MICROCREDITS",
        ];
        if executor_key.is_none()
            && let Some(name) = executor_related
                .iter()
                .find(|name| std::env::var_os(name).is_some())
        {
            return Err(ServerError::ProvingConfig(format!(
                "ZGAME_ALEO_EXECUTOR_PRIVATE_KEY is required when {name} is set"
            )));
        }
        let execution = executor_key
            .map(|private_key| -> Result<ExecutionConfig, ServerError> {
                Ok(ExecutionConfig {
                    leo_bin: PathBuf::from(
                        std::env::var_os("ZGAME_ALEO_LEO_BIN").unwrap_or_else(|| "leo".into()),
                    ),
                    private_key,
                    rpc_url: rpc_url.to_owned(),
                    minimum_confirmations,
                    poll_interval: Duration::from_millis(parse_positive_env(
                        "ZGAME_ALEO_SUBMISSION_POLL_MS",
                        1_000,
                    )?),
                    priority_fee_microcredits: parse_nonnegative_env(
                        "ZGAME_ALEO_PRIORITY_FEE_MICROCREDITS",
                        0,
                    )?,
                })
            })
            .transpose()?;
        Ok(Some(Self {
            data_dir: required("ZGAME_ALEO_DATA_DIR")?,
            manifest_path: PathBuf::from(manifest.expect("checked above")),
            keys_dir: required("ZGAME_ALEO_KEYS_DIR")?,
            deployment_digest,
            relations,
            poll_interval: Duration::from_millis(poll_millis),
            retry_base_seconds,
            retry_max_seconds,
            inclusion_observer_rpc_url,
            execution,
        }))
    }
}

fn parse_positive_env(name: &'static str, default: u64) -> Result<u64, ServerError> {
    let Some(value) = std::env::var_os(name) else {
        return Ok(default);
    };
    value
        .to_string_lossy()
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| ServerError::ProvingConfig(format!("{name} must be a positive integer")))
}

fn parse_nonnegative_env(name: &'static str, default: u64) -> Result<u64, ServerError> {
    let Some(value) = std::env::var_os(name) else {
        return Ok(default);
    };
    value
        .to_string_lossy()
        .parse::<u64>()
        .map_err(|_| ServerError::ProvingConfig(format!("{name} must be a nonnegative integer")))
}

fn parse_timeout_blocks_env(name: &'static str, default: u32) -> Result<u32, ServerError> {
    u32::try_from(parse_positive_env(name, u64::from(default))?).map_err(|_| {
        ServerError::ProvingConfig(format!("{name} exceeds the maximum Aleo block height"))
    })
}

fn parse_relation(value: &str) -> Option<RelationKind> {
    match value {
        "check_continue" => Some(RelationKind::CheckContinue),
        "call_continue" => Some(RelationKind::CallContinue),
        "raise_continue" => Some(RelationKind::RaiseContinue),
        "bet_continue" => Some(RelationKind::BetContinue),
        "fold_continue" => Some(RelationKind::FoldContinue),
        "check_round_advance" => Some(RelationKind::CheckRoundAdvance),
        "call_round_advance" => Some(RelationKind::CallRoundAdvance),
        "reveal_complete" => Some(RelationKind::RevealComplete),
        "showdown_ready" => Some(RelationKind::ShowdownReady),
        "showdown_ready_rit" => Some(RelationKind::ShowdownReadyRit),
        "showdown_terminal" => Some(RelationKind::ShowdownTerminal),
        "showdown_terminal_rit" => Some(RelationKind::ShowdownTerminalRit),
        "next_hand" => Some(RelationKind::NextHand),
        "fold_uncontested_terminal" => Some(RelationKind::FoldUncontestedTerminal),
        _ => None,
    }
}

struct GameStore {
    tables: HashMap<String, TableRecord>,
    previews: HashMap<String, StoredPreview>,
    mock_jobs: HashMap<String, StoredJob>,
    nonce: u64,
    snapshot_path: Option<PathBuf>,
    sync_persistence: bool,
}

impl GameStore {
    #[cfg(test)]
    fn open(snapshot_path: Option<PathBuf>) -> Result<Self, ServerError> {
        Self::open_with_sync(snapshot_path, true)
    }

    fn open_with_sync(
        snapshot_path: Option<PathBuf>,
        sync_persistence: bool,
    ) -> Result<Self, ServerError> {
        let Some(path) = snapshot_path else {
            return Ok(Self {
                sync_persistence,
                ..Self::default()
            });
        };
        if !path.exists() {
            return Ok(Self {
                snapshot_path: Some(path),
                sync_persistence,
                ..Self::default()
            });
        }
        let bytes = fs::read(&path).map_err(|error| ServerError::GameStore(error.to_string()))?;
        let schema_version = bytes
            .get(..2)
            .and_then(|value| value.try_into().ok())
            .map(u16::from_le_bytes)
            .ok_or_else(|| {
                ServerError::GameStore(format!("decode {}: missing schema", path.display()))
            })?;
        let snapshot = match schema_version {
            GAME_SNAPSHOT_SCHEMA_VERSION => {
                DurableGameSnapshot::try_from_slice(&bytes).map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
            }
            5 => DurableGameSnapshotV5::try_from_slice(&bytes)
                .map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
                .into_current(),
            3 => DurableGameSnapshotV3::try_from_slice(&bytes)
                .map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
                .into_current(),
            4 => DurableGameSnapshotV4::try_from_slice(&bytes)
                .map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
                .into_current(),
            2 => DurableGameSnapshotV2::try_from_slice(&bytes)
                .map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
                .into_current(),
            1 => DurableGameSnapshotV1::try_from_slice(&bytes)
                .map_err(|error| {
                    ServerError::GameStore(format!("decode {}: {error}", path.display()))
                })?
                .into_current(),
            other => {
                return Err(ServerError::GameStore(format!(
                    "unsupported game snapshot schema {other}",
                )));
            }
        };
        let mut tables = HashMap::with_capacity(snapshot.tables.len());
        for durable in snapshot.tables {
            let table = TableRecord::from_durable(durable).map_err(ServerError::GameStore)?;
            if tables.insert(table.id.clone(), table).is_some() {
                return Err(ServerError::GameStore(
                    "game snapshot contains duplicate table IDs".into(),
                ));
            }
        }
        Ok(Self {
            tables,
            previews: HashMap::new(),
            mock_jobs: HashMap::new(),
            nonce: snapshot.nonce,
            snapshot_path: Some(path),
            sync_persistence,
        })
    }

    fn next_nonce(&mut self) -> u64 {
        self.nonce = self.nonce.saturating_add(1);
        self.nonce
    }

    fn snapshot_payload(&self) -> SnapshotPayload {
        SnapshotPayload {
            nonce: self.nonce,
            tables: self.tables.values().cloned().collect(),
            sync_persistence: self.sync_persistence,
        }
    }

    fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.snapshot_path else {
            return Ok(());
        };
        let payload = self.snapshot_payload();
        write_snapshot_payload(path, payload)
    }
}

fn write_snapshot_payload(path: &StdPath, payload: SnapshotPayload) -> Result<(), String> {
    let mut tables = payload
        .tables
        .iter()
        .map(TableRecord::to_durable)
        .collect::<Result<Vec<_>, _>>()?;
    tables.sort_by(|left, right| left.id.cmp(&right.id));
    let bytes = borsh::to_vec(&DurableGameSnapshot {
        schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
        nonce: payload.nonce,
        tables,
    })
    .map_err(|error| format!("encode game snapshot: {error}"))?;
    write_snapshot_bytes(path, &bytes, payload.sync_persistence)
}

fn write_snapshot_bytes(
    path: &StdPath,
    bytes: &[u8],
    sync_persistence: bool,
) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| "game snapshot path has no parent".to_owned())?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let temporary = temporary_snapshot_path(path);
    let mut file = File::create(&temporary).map_err(|error| error.to_string())?;
    file.write_all(bytes).map_err(|error| error.to_string())?;
    if sync_persistence {
        file.sync_all().map_err(|error| error.to_string())?;
    }
    fs::rename(&temporary, path).map_err(|error| error.to_string())?;
    if sync_persistence {
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

impl Default for GameStore {
    fn default() -> Self {
        Self {
            tables: HashMap::new(),
            previews: HashMap::new(),
            mock_jobs: HashMap::new(),
            nonce: 0,
            snapshot_path: None,
            sync_persistence: true,
        }
    }
}

/// Server gameplay storage is deliberately independent from the proof-mode
/// store. The table map is only touched to look up an `Arc`; each table then
/// has its own lock, so actions on unrelated tables can proceed concurrently.
struct ServerGameStore {
    tables: RwLock<HashMap<String, Arc<Mutex<TableRecord>>>>,
    nonce: AtomicU64,
    snapshot_path: Option<PathBuf>,
    sync_persistence: bool,
    snapshot_writer: Option<Arc<AsyncSnapshotWriter>>,
}

/// One process-wide invalidation stream is enough for both table and lobby
/// subscribers. Messages carry only a table ID; every client snapshot is
/// rebuilt from authoritative state after receiving the invalidation.
#[derive(Clone)]
struct GameEventHub {
    sender: broadcast::Sender<String>,
}

impl GameEventHub {
    fn new() -> Self {
        let (sender, _) = broadcast::channel(256);
        Self { sender }
    }

    fn subscribe(&self) -> broadcast::Receiver<String> {
        self.sender.subscribe()
    }

    fn publish(&self, table_id: &str) {
        let _ = self.sender.send(table_id.to_owned());
    }
}

impl ServerGameStore {
    fn from_game(game: GameStore, snapshot_writer: Option<Arc<AsyncSnapshotWriter>>) -> Self {
        let tables = game
            .tables
            .into_iter()
            .map(|(id, mut table)| {
                migrate_legacy_server_table(&mut table);
                (id, Arc::new(Mutex::new(table)))
            })
            .collect();
        Self {
            tables: RwLock::new(tables),
            nonce: AtomicU64::new(game.nonce),
            snapshot_path: game.snapshot_path,
            sync_persistence: game.sync_persistence,
            snapshot_writer,
        }
    }

    fn next_nonce(&self) -> u64 {
        self.nonce.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    fn table(&self, table_id: &str) -> Option<Arc<Mutex<TableRecord>>> {
        self.tables.read().ok()?.get(table_id).cloned()
    }

    fn table_refs(&self) -> Result<Vec<Arc<Mutex<TableRecord>>>, ApiError> {
        self.tables
            .read()
            .map_err(|_| ApiError::unavailable("server table map lock is poisoned"))
            .map(|tables| tables.values().cloned().collect())
    }

    fn insert_table(&self, table: TableRecord) -> Result<(), ApiError> {
        let id = table.id.clone();
        let mut tables = self
            .tables
            .write()
            .map_err(|_| ApiError::unavailable("server table map lock is poisoned"))?;
        if tables.contains_key(&id) {
            return Err(ApiError::conflict("Aleo table already exists"));
        }
        tables.insert(id, Arc::new(Mutex::new(table)));
        Ok(())
    }

    fn snapshot_payload(&self) -> SnapshotPayload {
        let tables = self
            .tables
            .read()
            .map(|tables| {
                tables
                    .values()
                    .filter_map(|table| table.lock().ok().map(|table| table.clone()))
                    .collect()
            })
            .unwrap_or_default();
        SnapshotPayload {
            nonce: self.nonce.load(Ordering::Relaxed),
            tables,
            sync_persistence: self.sync_persistence,
        }
    }

    fn persist(&self) -> Result<(), String> {
        // A process without durable game storage should keep the action path
        // entirely in memory. In particular, do not clone every table just
        // to discover that there is no destination to write it to.
        if self.snapshot_writer.is_none() && self.snapshot_path.is_none() {
            return Ok(());
        }
        let payload = self.snapshot_payload();
        if let Some(writer) = &self.snapshot_writer {
            writer.submit(payload);
            return Ok(());
        }
        let Some(path) = &self.snapshot_path else {
            return Ok(());
        };
        write_snapshot_payload(path, payload)
    }

    /// Queue only the table that changed. The snapshot writer merges this
    /// update with its in-memory table set and performs the full atomic file
    /// replacement off the request thread.
    fn persist_table(&self, table_id: &str) -> Result<(), String> {
        if self.snapshot_writer.is_none() && self.snapshot_path.is_none() {
            return Ok(());
        }
        let table = self
            .table(table_id)
            .ok_or_else(|| format!("table {table_id} disappeared before persistence"))?
            .lock()
            .map_err(|_| "server table lock is poisoned".to_owned())?
            .clone();
        if let Some(writer) = &self.snapshot_writer {
            writer.submit_table(
                self.nonce.load(Ordering::Relaxed),
                table,
                self.sync_persistence,
            );
            return Ok(());
        }
        self.persist()
    }

    fn persist_table_snapshot(&self, table: TableRecord) -> Result<(), String> {
        if self.snapshot_writer.is_none() && self.snapshot_path.is_none() {
            return Ok(());
        }
        if let Some(writer) = &self.snapshot_writer {
            writer.submit_table(
                self.nonce.load(Ordering::Relaxed),
                table,
                self.sync_persistence,
            );
            return Ok(());
        }
        self.persist()
    }
}

#[derive(Clone)]
enum TablePhase {
    Betting(BettingTableState),
    Reveal(RevealTableState),
    Ready(ShowdownReadyTableState),
    Terminal(TerminalTableState),
    Server(server_holdem::ServerHoldemState),
}

#[derive(Clone)]
struct TableRecord {
    id: String,
    /// Stable lobby position. Legacy tables have no slot and are never shown
    /// in the six-table lobby.
    lobby_slot: Option<u8>,
    players: Vec<String>,
    buy_in: u64,
    buy_in_intents: Vec<BuyInIntent>,
    funding_transactions: Vec<FundingRecord>,
    phase: TablePhase,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    settlement_history: Vec<SettlementRecord>,
    pending_leave_mask: u16,
    leaves: Vec<LeaveRecord>,
    turn_started_at: u64,
    chain: TableChainState,
}

/// A short-lived seat reservation created before a wallet broadcasts its
/// public-credit transfer. The transfer itself cannot carry arbitrary table
/// metadata, so binding it to this durable, wallet-authenticated intent keeps
/// a payment from being applied to another table or seat.
#[derive(Debug, Clone, BorshSerialize, BorshDeserialize)]
struct BuyInIntent {
    id: String,
    seat: u8,
    address: String,
    amount: u64,
    expires_at: u64,
}

/// A finalized public-credit transfer consumed exactly once as poker funding.
#[derive(Debug, Clone, BorshSerialize, BorshDeserialize)]
struct FundingRecord {
    seat: u8,
    address: String,
    amount: u64,
    microcredits: u64,
    transaction_id: String,
    block_height: u32,
}

#[derive(Debug, Clone, Serialize, BorshSerialize, BorshDeserialize)]
struct SettlementRecord {
    hand_id: u32,
    winner_mask: u16,
    gross_pot: u64,
    payouts: [u64; MAX_SEATS],
    status: SettlementStatus,
    transaction_id: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "snake_case")]
enum SettlementStatus {
    Pending,
    Submitted,
    Confirmed,
    Failed,
}

#[derive(Debug, Clone, Serialize, BorshSerialize, BorshDeserialize)]
struct LeaveRecord {
    seat: u8,
    address: String,
    requested_hand_id: u32,
    amount: Option<u64>,
    status: LeaveStatus,
    transaction_id: Option<String>,
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize, BorshSerialize, BorshDeserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum LeaveStatus {
    Requested,
    Ready,
    Pending,
    Submitted,
    Confirmed,
    Failed,
}

#[derive(Clone, BorshSerialize, BorshDeserialize)]
enum TableChainState {
    Mock,
    Prepared {
        expected: ExpectedAleoHead,
        call: AleoCallResponse,
    },
    Submitted {
        expected: ExpectedAleoHead,
        transaction_id: String,
    },
    Confirmed {
        transaction_id: String,
        block_height: u32,
    },
}

#[derive(Debug, Clone, Serialize, BorshSerialize, BorshDeserialize)]
struct AleoCallResponse {
    program: String,
    function: String,
    inputs: Vec<String>,
}

const GAME_SNAPSHOT_SCHEMA_VERSION: u16 = 6;
const SERVER_HAND_INTERMISSION_SECONDS: u64 = 10;

#[derive(BorshSerialize, BorshDeserialize)]
struct DurableGameSnapshot {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecord>,
}

/// Snapshot layout before wallet-funded public-credit buy-ins were persisted.
#[derive(BorshDeserialize)]
struct DurableGameSnapshotV5 {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecordV5>,
}

impl DurableGameSnapshotV5 {
    fn into_current(self) -> DurableGameSnapshot {
        debug_assert_eq!(self.schema_version, 5);
        DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables: self.tables.into_iter().map(|table| DurableTableRecord {
                id: table.id,
                players: table.players,
                phase_kind: table.phase_kind,
                phase_bytes: table.phase_bytes,
                deck: table.deck,
                last_job: table.last_job,
                settlement: table.settlement,
                settlement_history: table.settlement_history,
                pending_leave_mask: table.pending_leave_mask,
                leaves: table.leaves,
                turn_started_at: table.turn_started_at,
                chain: table.chain,
                buy_in: table.buy_in,
                lobby_slot: table.lobby_slot,
                buy_in_intents: Vec::new(),
                funding_transactions: Vec::new(),
            }).collect(),
        }
    }
}

/// Snapshot layout used before settlements were retained per hand.
#[derive(BorshDeserialize)]
struct DurableGameSnapshotV3 {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecordV3>,
}

/// Snapshot layout used before fixed lobby slots were persisted.
#[derive(BorshDeserialize)]
struct DurableGameSnapshotV4 {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecordV4>,
}

impl DurableGameSnapshotV4 {
    fn into_current(self) -> DurableGameSnapshot {
        debug_assert_eq!(self.schema_version, 4);
        DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables: self
                .tables
                .into_iter()
                .map(|table| DurableTableRecord {
                    id: table.id,
                    players: table.players,
                    phase_kind: table.phase_kind,
                    phase_bytes: table.phase_bytes,
                    deck: table.deck,
                    last_job: table.last_job,
                    settlement: table.settlement,
                    settlement_history: table.settlement_history,
                    pending_leave_mask: table.pending_leave_mask,
                    leaves: table.leaves,
                    turn_started_at: table.turn_started_at,
                    chain: table.chain,
                    buy_in: table.buy_in,
                    lobby_slot: None,
                    buy_in_intents: Vec::new(),
                    funding_transactions: Vec::new(),
                })
                .collect(),
        }
    }
}

impl DurableGameSnapshotV3 {
    fn into_current(self) -> DurableGameSnapshot {
        debug_assert_eq!(self.schema_version, 3);
        DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables: self
                .tables
                .into_iter()
                .map(|table| DurableTableRecord {
                    id: table.id,
                    players: table.players,
                    phase_kind: table.phase_kind,
                    phase_bytes: table.phase_bytes,
                    deck: table.deck,
                    last_job: table.last_job,
                    settlement: table.settlement,
                    settlement_history: Vec::new(),
                    pending_leave_mask: 0,
                    leaves: Vec::new(),
                    turn_started_at: table.turn_started_at,
                    chain: table.chain,
                    buy_in: table.buy_in,
                    lobby_slot: None,
                    buy_in_intents: Vec::new(),
                    funding_transactions: Vec::new(),
                })
                .collect(),
        }
    }
}

/// Snapshot layout used before buy-in commitments were persisted.
#[derive(BorshDeserialize)]
struct DurableGameSnapshotV2 {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecordV2>,
}

impl DurableGameSnapshotV2 {
    fn into_current(self) -> DurableGameSnapshot {
        debug_assert_eq!(self.schema_version, 2);
        DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables: self
                .tables
                .into_iter()
                .map(|table| DurableTableRecord {
                    id: table.id,
                    players: table.players,
                    phase_kind: table.phase_kind,
                    phase_bytes: table.phase_bytes,
                    deck: table.deck,
                    last_job: table.last_job,
                    settlement: table.settlement,
                    settlement_history: Vec::new(),
                    pending_leave_mask: 0,
                    leaves: Vec::new(),
                    turn_started_at: table.turn_started_at,
                    chain: table.chain,
                    buy_in: server_holdem::DEFAULT_BUY_IN,
                    lobby_slot: None,
                    buy_in_intents: Vec::new(),
                    funding_transactions: Vec::new(),
                })
                .collect(),
        }
    }
}

/// Snapshot layout used before server settlement records and turn clocks were
/// persisted. Keep this decoder so a live server can upgrade in place.
#[derive(BorshDeserialize)]
struct DurableGameSnapshotV1 {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecordV1>,
}

impl DurableGameSnapshotV1 {
    fn into_current(self) -> DurableGameSnapshot {
        debug_assert_eq!(self.schema_version, 1);
        DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables: self
                .tables
                .into_iter()
                .map(|table| DurableTableRecord {
                    id: table.id,
                    players: table.players,
                    phase_kind: table.phase_kind,
                    phase_bytes: table.phase_bytes,
                    deck: table.deck,
                    last_job: table.last_job,
                    settlement: None,
                    settlement_history: Vec::new(),
                    pending_leave_mask: 0,
                    leaves: Vec::new(),
                    turn_started_at: unix_seconds(),
                    chain: table.chain,
                    buy_in: server_holdem::DEFAULT_BUY_IN,
                    lobby_slot: None,
                    buy_in_intents: Vec::new(),
                    funding_transactions: Vec::new(),
                })
                .collect(),
        }
    }
}

#[derive(BorshSerialize, BorshDeserialize)]
struct DurableTableRecord {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    settlement_history: Vec<SettlementRecord>,
    pending_leave_mask: u16,
    leaves: Vec<LeaveRecord>,
    turn_started_at: u64,
    chain: TableChainState,
    buy_in: u64,
    lobby_slot: Option<u8>,
    buy_in_intents: Vec<BuyInIntent>,
    funding_transactions: Vec<FundingRecord>,
}

#[derive(BorshDeserialize)]
struct DurableTableRecordV5 {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    settlement_history: Vec<SettlementRecord>,
    pending_leave_mask: u16,
    leaves: Vec<LeaveRecord>,
    turn_started_at: u64,
    chain: TableChainState,
    buy_in: u64,
    lobby_slot: Option<u8>,
}

#[derive(BorshDeserialize)]
struct DurableTableRecordV3 {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    turn_started_at: u64,
    chain: TableChainState,
    buy_in: u64,
}

#[derive(BorshDeserialize)]
struct DurableTableRecordV4 {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    settlement_history: Vec<SettlementRecord>,
    pending_leave_mask: u16,
    leaves: Vec<LeaveRecord>,
    turn_started_at: u64,
    chain: TableChainState,
    buy_in: u64,
}

#[derive(BorshDeserialize)]
struct DurableTableRecordV2 {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    settlement: Option<SettlementRecord>,
    turn_started_at: u64,
    chain: TableChainState,
}

#[derive(BorshDeserialize)]
struct DurableTableRecordV1 {
    id: String,
    players: Vec<String>,
    phase_kind: u8,
    phase_bytes: Vec<u8>,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    chain: TableChainState,
}

impl TableRecord {
    fn to_durable(&self) -> Result<DurableTableRecord, String> {
        let (phase_kind, phase_bytes) = match &self.phase {
            TablePhase::Betting(state) => (0, state.encode_state_v1()),
            TablePhase::Reveal(state) => (1, state.encode_state_v1()),
            TablePhase::Ready(state) => (2, state.encode_state_v1()),
            TablePhase::Terminal(state) => (3, state.encode_state_v1()),
            TablePhase::Server(state) => (
                4,
                borsh::to_vec(state)
                    .map_err(|error| aleo_game::GameError::Invalid(error.to_string())),
            ),
        };
        Ok(DurableTableRecord {
            id: self.id.clone(),
            players: self.players.clone(),
            phase_kind,
            phase_bytes: phase_bytes.map_err(|error| error.to_string())?,
            deck: self.deck,
            last_job: self.last_job.clone(),
            settlement: self.settlement.clone(),
            settlement_history: self.settlement_history.clone(),
            pending_leave_mask: self.pending_leave_mask,
            leaves: self.leaves.clone(),
            turn_started_at: self.turn_started_at,
            chain: self.chain.clone(),
            buy_in: self.buy_in,
            lobby_slot: self.lobby_slot,
            buy_in_intents: self.buy_in_intents.clone(),
            funding_transactions: self.funding_transactions.clone(),
        })
    }

    fn from_durable(value: DurableTableRecord) -> Result<Self, String> {
        aleo_varuna::validate_deck_permutation(&value.deck)?;
        let phase = match value.phase_kind {
            0 => TablePhase::Betting(
                BettingTableState::decode_state_v1(&value.phase_bytes)
                    .map_err(|error| error.to_string())?,
            ),
            1 => TablePhase::Reveal(
                RevealTableState::decode_state_v1(&value.phase_bytes)
                    .map_err(|error| error.to_string())?,
            ),
            2 => TablePhase::Ready(
                ShowdownReadyTableState::decode_state_v1(&value.phase_bytes)
                    .map_err(|error| error.to_string())?,
            ),
            3 => TablePhase::Terminal(
                TerminalTableState::decode_state_v1(&value.phase_bytes)
                    .map_err(|error| error.to_string())?,
            ),
            4 => TablePhase::Server(
                server_holdem::ServerHoldemState::try_from_slice(&value.phase_bytes)
                    .map_err(|error| error.to_string())?,
            ),
            other => return Err(format!("unknown durable table phase {other}")),
        };
        if let TablePhase::Server(state) = &phase {
            state.validate_persisted()?;
            if state.deck != value.deck {
                return Err("durable server table deck differs from its game state".into());
            }
        }
        let logical = match &phase {
            TablePhase::Betting(state) => Some(state.logical_head()),
            TablePhase::Reveal(state) => Some(state.logical_head()),
            TablePhase::Ready(state) => Some(state.logical_head()),
            TablePhase::Terminal(state) => Some(state.logical_head()),
            TablePhase::Server(_) => None,
        }
        .transpose()
        .map_err(|error| error.to_string())?;
        if let Some(logical) = logical
            && hex::encode(logical.table_id) != value.id
        {
            return Err("durable table ID differs from its Aleo-native state".into());
        }
        if value.players.len()
            != usize::from(match &phase {
                TablePhase::Betting(state) => state.global.seat_capacity,
                TablePhase::Reveal(state) => state.global.seat_capacity,
                TablePhase::Ready(state) => state.global.seat_capacity,
                TablePhase::Terminal(state) => state.global.seat_capacity,
                TablePhase::Server(_) => server_holdem::SEATS as u8,
            })
        {
            return Err("durable player list differs from Aleo seat capacity".into());
        }
        let server_phase = matches!(&phase, TablePhase::Server(_));
        if value.players.iter().any(String::is_empty) && !server_phase {
            return Err("durable player list contains an empty identity".into());
        }
        if let TablePhase::Server(state) = &phase {
            for (index, address) in value.players.iter().enumerate() {
                if address.is_empty() && state.seats[index].stack > 0 {
                    return Err("durable server table has an empty funded seat".into());
                }
            }
        }
        match &value.chain {
            TableChainState::Mock => {}
            TableChainState::Prepared { expected, call } => {
                expected.validate().map_err(|error| error.to_string())?;
                if logical.is_some_and(|logical| expected.logical != logical)
                    || call.program.is_empty()
                    || call.function.is_empty()
                    || call.inputs.is_empty()
                {
                    return Err("durable prepared table creation is not canonical".into());
                }
            }
            TableChainState::Submitted {
                expected,
                transaction_id,
            } => {
                expected.validate().map_err(|error| error.to_string())?;
                if logical.is_some_and(|logical| expected.logical != logical)
                    || transaction_id.is_empty()
                {
                    return Err("durable submitted table creation is not canonical".into());
                }
            }
            TableChainState::Confirmed {
                transaction_id,
                block_height,
            } => {
                if transaction_id.is_empty() || *block_height == 0 {
                    return Err("durable confirmed table creation is not canonical".into());
                }
            }
        }
        Ok(Self {
            id: value.id,
            lobby_slot: value.lobby_slot,
            players: value.players,
            buy_in: value.buy_in,
            buy_in_intents: value.buy_in_intents,
            funding_transactions: value.funding_transactions,
            phase,
            deck: value.deck,
            last_job: value.last_job,
            settlement: value.settlement,
            settlement_history: value.settlement_history,
            pending_leave_mask: value.pending_leave_mask,
            leaves: value.leaves,
            turn_started_at: value.turn_started_at,
            chain: value.chain,
        })
    }
}

fn migrate_legacy_server_table(table: &mut TableRecord) {
    let TablePhase::Betting(state) = &table.phase else {
        return;
    };
    let seats = std::array::from_fn(|index| {
        let seat = state.seats[index];
        server_holdem::ServerSeat {
            stack: seat.stack,
            bet: seat.bet,
            total_bet: seat.total_bet,
            folded: seat.folded,
            all_in: seat.all_in,
        }
    });
    let pot = seats
        .iter()
        .map(|seat| seat.total_bet)
        .fold(0u64, u64::saturating_add);
    if let Ok(server) = server_holdem::ServerHoldemState::from_legacy(
        table.deck,
        state.global.hand_id,
        state.global.call_seq,
        state.global.street,
        state.global.button,
        state.global.current_turn,
        state.global.current_bet,
        state.global.min_raise,
        pot,
        state.global.acted_mask,
        seats,
    ) {
        table.deck = server.deck;
        table.phase = TablePhase::Server(server);
    }
}

/// A server-side hand has already resolved once a settlement record is paired
/// with the next hand (or the state is terminal). At that point a seat whose
/// stack is zero can no longer participate in a showdown or receive a payout.
/// Keep the fixed seat index, but release its identity so it is represented as
/// an open seat in snapshots and cannot occupy the lobby/table seat again.
fn clear_settled_zero_stack_players(table: &mut TableRecord) -> bool {
    let safe_to_clear = match &table.phase {
        TablePhase::Server(state) => {
            state.finished
                || table
                    .settlement
                    .as_ref()
                    .is_some_and(|settlement| settlement.hand_id.saturating_add(1) == state.hand_id)
        }
        _ => false,
    };
    if !safe_to_clear {
        return false;
    }
    let TablePhase::Server(state) = &table.phase else {
        return false;
    };
    let mut zero_stack = [false; server_holdem::SEATS];
    for (index, seat) in state.seats.iter().enumerate() {
        zero_stack[index] = seat.stack == 0;
    }
    let mut changed = false;
    for (index, address) in table.players.iter_mut().enumerate() {
        if zero_stack[index] && !address.is_empty() {
            address.clear();
            changed = true;
        }
    }
    changed
}

fn temporary_snapshot_path(path: &StdPath) -> PathBuf {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    PathBuf::from(temporary)
}

struct StoredPreview {
    table_id: String,
    actor: String,
    message: Vec<u8>,
    prepared: PreparedBettingAction,
    created_at: u64,
}

#[derive(Clone)]
struct StoredJob {
    relation: RelationKind,
    status: String,
    error: Option<String>,
}

/// A snapshot writer for server gameplay. Request handlers only clone the
/// small in-memory table records and replace the pending snapshot; encoding
/// and the atomic rename happen on a dedicated thread. This keeps disk I/O
/// and Borsh encoding out of the action latency path while always converging
/// to the newest state when several actions arrive together.
struct AsyncSnapshotWriter {
    path: PathBuf,
    state: Mutex<SnapshotWriterState>,
    wake: Condvar,
}

struct SnapshotWriterState {
    nonce: u64,
    tables: HashMap<String, TableRecord>,
    sync_persistence: bool,
    dirty: bool,
}

struct SnapshotPayload {
    nonce: u64,
    tables: Vec<TableRecord>,
    sync_persistence: bool,
}

impl AsyncSnapshotWriter {
    fn start(path: PathBuf, initial: SnapshotPayload) -> Arc<Self> {
        let writer = Arc::new(Self {
            path,
            state: Mutex::new(SnapshotWriterState {
                nonce: initial.nonce,
                tables: initial
                    .tables
                    .into_iter()
                    .map(|table| (table.id.clone(), table))
                    .collect(),
                sync_persistence: initial.sync_persistence,
                dirty: false,
            }),
            wake: Condvar::new(),
        });
        let worker = Arc::clone(&writer);
        thread::Builder::new()
            .name("zgame-snapshot-writer".into())
            .spawn(move || worker.run())
            .expect("failed to start zgame snapshot writer");
        writer
    }

    fn submit(&self, payload: SnapshotPayload) {
        if let Ok(mut state) = self.state.lock() {
            let sync_persistence = payload.sync_persistence;
            state.nonce = payload.nonce;
            state.tables = payload
                .tables
                .into_iter()
                .map(|table| (table.id.clone(), table))
                .collect();
            state.sync_persistence = sync_persistence;
            state.dirty = true;
            self.wake.notify_one();
        }
    }

    fn submit_table(&self, nonce: u64, table: TableRecord, sync_persistence: bool) {
        if let Ok(mut state) = self.state.lock() {
            state.nonce = state.nonce.max(nonce);
            state.tables.insert(table.id.clone(), table);
            state.sync_persistence = sync_persistence;
            state.dirty = true;
            self.wake.notify_one();
        }
    }

    fn run(&self) {
        loop {
            let payload = {
                let mut state = match self.state.lock() {
                    Ok(value) => value,
                    Err(_) => return,
                };
                while !state.dirty {
                    state = match self.wake.wait(state) {
                        Ok(value) => value,
                        Err(_) => return,
                    };
                }
                // Coalesce bursts of actions from the same or nearby tables.
                // The request already returned after the in-memory update, so
                // a few milliseconds of batching materially reduces repeated
                // full-snapshot encodes without weakening atomic replacement.
                let (next, _) = match self
                    .wake
                    .wait_timeout(state, std::time::Duration::from_millis(5))
                {
                    Ok(value) => value,
                    Err(_) => return,
                };
                state = next;
                state.dirty = false;
                SnapshotPayload {
                    nonce: state.nonce,
                    tables: state.tables.values().cloned().collect(),
                    sync_persistence: state.sync_persistence,
                }
            };
            if let Err(error) = write_snapshot_payload(&self.path, payload) {
                tracing::error!(path = %self.path.display(), %error, "server snapshot write failed");
            }
        }
    }
}

#[derive(Clone)]
pub struct AppState {
    auth: Arc<WalletAuth>,
    network: AleoNetwork,
    rpc_url: String,
    inclusion_observer_rpc_url: Option<String>,
    minimum_confirmations: u32,
    betting_timeout_blocks: u32,
    reveal_timeout_blocks: u32,
    server_turn_timeout_seconds: u64,
    gameplay_mode: GameplayMode,
    table_operator: Option<String>,
    table_creation_execution: Option<ExecutionConfig>,
    settlement_execution: Option<ExecutionConfig>,
    settlement_program: String,
    game: Arc<Mutex<GameStore>>,
    snapshot_writer: Option<Arc<AsyncSnapshotWriter>>,
    server_game: Option<Arc<ServerGameStore>>,
    proving: Option<Arc<ProvingRuntime>>,
    events: GameEventHub,
}

impl AppState {
    pub fn new(config: &ServerConfig) -> Result<Self, ServerError> {
        let settlement_execution = config.settlement_execution.clone();
        let table_operator = config
            .proving
            .as_ref()
            .and_then(|proving| proving.execution.as_ref())
            .cloned()
            .or_else(|| settlement_execution.clone())
            .map(|execution| executor_address(config.network, &execution.private_key))
            .transpose()?;
        let table_creation_execution = config
            .proving
            .as_ref()
            .and_then(|proving| proving.execution.clone())
            .or(settlement_execution.clone());
        let game_snapshot = config
            .proving
            .as_ref()
            .map(|proving| proving.data_dir.join("game").join("game.borsh"))
            .or_else(|| {
                std::env::var_os("ZGAME_ALEO_DATA_DIR")
                    .map(PathBuf::from)
                    .map(|data_dir| data_dir.join("game").join("game.borsh"))
            });
        // Server actions are latency-sensitive. Atomic rename still keeps the
        // snapshot structurally valid, while skipping per-action fsync avoids
        // turning every check/call into a disk barrier. Proof mode retains
        // strict durability; production can opt back in with `1`/`true`.
        let sync_persistence = config.gameplay_mode == GameplayMode::Proof
            || std::env::var("ZGAME_ALEO_SYNC_PERSIST")
                .map(|value| {
                    !matches!(
                        value.trim().to_ascii_lowercase().as_str(),
                        "0" | "false" | "no"
                    )
                })
                .unwrap_or(false);
        let loaded_game = GameStore::open_with_sync(game_snapshot, sync_persistence)?;
        let mut loaded_game = loaded_game;
        if config.gameplay_mode == GameplayMode::Server {
            for table in loaded_game.tables.values_mut() {
                migrate_legacy_server_table(table);
                clear_settled_zero_stack_players(table);
            }
        }
        let snapshot_writer = (config.gameplay_mode == GameplayMode::Server)
            .then(|| loaded_game.snapshot_path.clone())
            .flatten()
            .map(|path| AsyncSnapshotWriter::start(path, loaded_game.snapshot_payload()));
        let (game, server_game) = if config.gameplay_mode == GameplayMode::Server {
            (
                Arc::new(Mutex::new(GameStore::default())),
                Some(Arc::new(ServerGameStore::from_game(
                    loaded_game,
                    snapshot_writer.clone(),
                ))),
            )
        } else {
            (Arc::new(Mutex::new(loaded_game)), None)
        };
        // Server gameplay deliberately does not start native proving workers.
        // The executor is retained for table genesis and the final receipt.
        let proving = (config.gameplay_mode == GameplayMode::Proof)
            .then(|| config.proving.as_ref())
            .flatten()
            .map(|proving| start_proving_runtime(proving, config.network, Arc::clone(&game)))
            .transpose()?
            .map(Arc::new);
        Ok(Self {
            auth: Arc::new(WalletAuth::new(
                config.network,
                config.audience.clone(),
                config.session_secret.clone(),
            )?),
            network: config.network,
            rpc_url: config.rpc_url.clone(),
            inclusion_observer_rpc_url: config.inclusion_observer_rpc_url.clone(),
            minimum_confirmations: config.minimum_confirmations,
            betting_timeout_blocks: config.betting_timeout_blocks,
            reveal_timeout_blocks: config.reveal_timeout_blocks,
            server_turn_timeout_seconds: config.server_turn_timeout_seconds,
            gameplay_mode: config.gameplay_mode,
            table_operator,
            table_creation_execution,
            settlement_execution,
            settlement_program: config.settlement_program.clone(),
            game,
            snapshot_writer,
            server_game,
            proving,
            events: GameEventHub::new(),
        })
    }
}

fn persist_game(state: &AppState, game: &GameStore) -> Result<(), String> {
    if let Some(writer) = &state.snapshot_writer {
        writer.submit(game.snapshot_payload());
        Ok(())
    } else {
        game.persist()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProvingStatus {
    enabled: bool,
    gameplay_mode: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_turn_timeout_seconds: Option<u64>,
    workers: Vec<ProvingWorkerStatus>,
    submission: Option<SubmissionWorkerStatus>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProvingWorkerStatus {
    relation: String,
    state: String,
    completed: u64,
    failed: u64,
    last_job: Option<String>,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubmissionWorkerStatus {
    state: String,
    prepared: u64,
    broadcast: u64,
    finalized: u64,
    failed: u64,
    last_job: Option<String>,
    last_transaction: Option<String>,
    last_error: Option<String>,
}

struct ProvingRuntime {
    shutdown: Arc<AtomicBool>,
    workers: Arc<RwLock<Vec<ProvingWorkerStatus>>>,
    submission: Option<Arc<RwLock<SubmissionWorkerStatus>>>,
    coordinator: Arc<Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>>,
    registry: AuthenticatedDeploymentRegistry,
}

impl ProvingRuntime {
    fn status(&self) -> ProvingStatus {
        ProvingStatus {
            enabled: true,
            gameplay_mode: "proof",
            server_turn_timeout_seconds: None,
            workers: self
                .workers
                .read()
                .map(|workers| workers.clone())
                .unwrap_or_default(),
            submission: self
                .submission
                .as_ref()
                .and_then(|status| status.read().ok().map(|status| status.clone())),
        }
    }
}

impl Drop for ProvingRuntime {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

fn start_proving_runtime(
    config: &ProvingConfig,
    network: AleoNetwork,
    game: Arc<Mutex<GameStore>>,
) -> Result<ProvingRuntime, ServerError> {
    let registry = AuthenticatedDeploymentRegistry::load(
        &config.manifest_path,
        &config.keys_dir,
        config.deployment_digest,
    )
    .map_err(|error| ServerError::Deployment(error.to_string()))?;
    let coordinator = Arc::new(Mutex::new(
        CoordinatorService::open(&config.data_dir, registry.clone())
            .map_err(|error| ServerError::Coordinator(error.to_string()))?,
    ));
    recover_game_store(&game, &coordinator, &registry)?;
    let workers = Arc::new(RwLock::new(
        config
            .relations
            .iter()
            .map(|relation| ProvingWorkerStatus {
                relation: relation_name(*relation).into(),
                state: "starting".into(),
                completed: 0,
                failed: 0,
                last_job: None,
                last_error: None,
            })
            .collect::<Vec<_>>(),
    ));
    let shutdown = Arc::new(AtomicBool::new(false));
    for (index, relation) in config.relations.iter().copied().enumerate() {
        let prover = match NativeRelationProver::load(&registry, relation) {
            Ok(prover) => prover,
            Err(error) => {
                shutdown.store(true, Ordering::Release);
                return Err(ServerError::Prover(error.to_string()));
            }
        };
        let coordinator = Arc::clone(&coordinator);
        let workers = Arc::clone(&workers);
        let worker_shutdown = Arc::clone(&shutdown);
        let poll_interval = config.poll_interval;
        let retry_base_seconds = config.retry_base_seconds;
        let retry_max_seconds = config.retry_max_seconds;
        if let Err(error) = thread::Builder::new()
            .name(format!("zgame-aleo-prover-{}", relation_name(relation)))
            .spawn(move || {
                run_proving_worker(
                    index,
                    prover,
                    coordinator,
                    workers,
                    worker_shutdown,
                    poll_interval,
                    retry_base_seconds,
                    retry_max_seconds,
                );
            })
        {
            shutdown.store(true, Ordering::Release);
            return Err(ServerError::Io(error));
        }
    }
    let submission = config.execution.as_ref().map(|_| {
        Arc::new(RwLock::new(SubmissionWorkerStatus {
            state: "starting".into(),
            prepared: 0,
            broadcast: 0,
            finalized: 0,
            failed: 0,
            last_job: None,
            last_transaction: None,
            last_error: None,
        }))
    });
    if let (Some(execution), Some(status)) = (&config.execution, &submission) {
        match network {
            AleoNetwork::Testnet => spawn_submission_worker::<TestnetV0>(
                execution.clone(),
                config.inclusion_observer_rpc_url.clone(),
                Arc::clone(&coordinator),
                registry.clone(),
                Arc::clone(status),
                Arc::clone(&shutdown),
                Arc::clone(&game),
                "testnet",
            )?,
            AleoNetwork::Mainnet => spawn_submission_worker::<MainnetV0>(
                execution.clone(),
                config.inclusion_observer_rpc_url.clone(),
                Arc::clone(&coordinator),
                registry.clone(),
                Arc::clone(status),
                Arc::clone(&shutdown),
                Arc::clone(&game),
                "mainnet",
            )?,
            AleoNetwork::Mock => {
                return Err(ServerError::ProvingConfig(
                    "the external Aleo executor cannot run in mock mode".into(),
                ));
            }
        }
    }
    Ok(ProvingRuntime {
        shutdown,
        workers,
        submission,
        coordinator,
        registry,
    })
}

fn recover_game_store(
    game: &Mutex<GameStore>,
    coordinator: &Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>,
    registry: &AuthenticatedDeploymentRegistry,
) -> Result<(), ServerError> {
    let service = coordinator
        .lock()
        .map_err(|_| ServerError::GameStore("coordinator mutex is poisoned".into()))?;
    let mut game = game
        .lock()
        .map_err(|_| ServerError::GameStore("game state mutex is poisoned".into()))?;
    let mut changed = false;
    for table in game.tables.values_mut() {
        if !matches!(table.chain, TableChainState::Confirmed { .. }) {
            continue;
        }
        let table_id: [u8; 32] = hex::decode(&table.id)
            .map_err(|_| ServerError::GameStore("durable table ID is not hexadecimal".into()))?
            .try_into()
            .map_err(|_| ServerError::GameStore("durable table ID is not 32 bytes".into()))?;
        let status = service
            .table_status(table_id)
            .map_err(|error| ServerError::GameStore(error.to_string()))?;
        let current = table_phase_head(&table.phase).map_err(ServerError::GameStore)?;
        if current == status.tentative_head {
            continue;
        }
        let job = service
            .job_for_post_head(table_id, status.tentative_head)
            .ok_or_else(|| {
                ServerError::GameStore("coordinator tentative head has no durable proof job".into())
            })?;
        let relation = relation_specs()
            .iter()
            .find_map(|spec| {
                registry
                    .relation(spec.relation)
                    .ok()
                    .filter(|deployment| {
                        deployment.parent.circuit_id == job.circuit_id
                            && deployment.parent.manifest_digest == job.manifest_digest
                    })
                    .map(|_| spec.relation)
            })
            .ok_or_else(|| {
                ServerError::GameStore(
                    "durable proof job is not bound to the authenticated deployment".into(),
                )
            })?;
        let artifact = service
            .tentative_state(job.job_id)
            .map_err(|error| ServerError::GameStore(error.to_string()))?;
        if artifact.codec != aleo_service::GAME_STATE_CODEC_V1
            || artifact.head != status.tentative_head
        {
            return Err(ServerError::GameStore(
                "coordinator tentative state uses an unsupported game codec".into(),
            ));
        }
        let phase =
            decode_table_phase(relation, &artifact.bytes).map_err(ServerError::GameStore)?;
        if table_phase_head(&phase).map_err(ServerError::GameStore)? != status.tentative_head {
            return Err(ServerError::GameStore(
                "decoded game phase differs from the coordinator tentative head".into(),
            ));
        }
        table.phase = phase;
        if relation == RelationKind::NextHand {
            let payload = service
                .proving_payload(job.job_id)
                .map_err(|error| ServerError::GameStore(error.to_string()))?;
            table.deck = PreparedNextHand::decode_witness_v1(&payload.witness)
                .map_err(|error| ServerError::GameStore(error.to_string()))?
                .deck;
        }
        table.last_job = Some(hex::encode(job.job_id));
        changed = true;
    }
    if changed {
        game.persist().map_err(ServerError::GameStore)?;
    }
    Ok(())
}

fn decode_table_phase(relation: RelationKind, bytes: &[u8]) -> Result<TablePhase, String> {
    match relation {
        RelationKind::CheckContinue
        | RelationKind::CallContinue
        | RelationKind::RaiseContinue
        | RelationKind::BetContinue
        | RelationKind::FoldContinue
        | RelationKind::BettingTimeoutContinue
        | RelationKind::RevealComplete
        | RelationKind::NextHand => BettingTableState::decode_state_v1(bytes)
            .map(TablePhase::Betting)
            .map_err(|error| error.to_string()),
        RelationKind::CheckRoundAdvance | RelationKind::CallRoundAdvance => {
            RevealTableState::decode_state_v1(bytes)
                .map(TablePhase::Reveal)
                .map_err(|error| error.to_string())
        }
        RelationKind::ShowdownReady | RelationKind::ShowdownReadyRit => {
            ShowdownReadyTableState::decode_state_v1(bytes)
                .map(TablePhase::Ready)
                .map_err(|error| error.to_string())
        }
        RelationKind::ShowdownTerminal
        | RelationKind::ShowdownTerminalRit
        | RelationKind::FoldUncontestedTerminal
        | RelationKind::BettingTimeoutTerminal => TerminalTableState::decode_state_v1(bytes)
            .map(TablePhase::Terminal)
            .map_err(|error| error.to_string()),
    }
}

fn table_phase_head(phase: &TablePhase) -> Result<aleo_finality::LogicalHead, String> {
    match phase {
        TablePhase::Betting(state) => state.logical_head(),
        TablePhase::Reveal(state) => state.logical_head(),
        TablePhase::Ready(state) => state.logical_head(),
        TablePhase::Terminal(state) => state.logical_head(),
        TablePhase::Server(_) => Err(aleo_game::GameError::Invalid(
            "server phase has no Aleo logical head".into(),
        )),
    }
    .map_err(|error| error.to_string())
}

fn run_proving_worker(
    index: usize,
    mut prover: NativeRelationProver,
    coordinator: Arc<Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>>,
    workers: Arc<RwLock<Vec<ProvingWorkerStatus>>>,
    shutdown: Arc<AtomicBool>,
    poll_interval: Duration,
    retry_base_seconds: u64,
    retry_max_seconds: u64,
) {
    update_worker(&workers, index, |status| status.state = "idle".into());
    while !shutdown.load(Ordering::Acquire) {
        let now = unix_seconds();
        let claimed = match coordinator.lock() {
            Ok(mut service) => service.claim_for_prover(
                prover.binding(),
                now,
                retry_base_seconds,
                retry_max_seconds,
            ),
            Err(_) => {
                update_worker(&workers, index, |status| {
                    status.state = "failed".into();
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some("coordinator mutex is poisoned".into());
                });
                return;
            }
        };
        let claimed = match claimed {
            Ok(Some(claimed)) => claimed,
            Ok(None) => {
                thread::sleep(poll_interval);
                continue;
            }
            Err(error) => {
                update_worker(&workers, index, |status| {
                    status.state = "backoff".into();
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some(error.to_string());
                });
                thread::sleep(poll_interval);
                continue;
            }
        };
        let (job_id, claimed) = claimed;
        let job_hex = hex::encode(job_id);
        update_worker(&workers, index, |status| {
            status.state = "proving".into();
            status.last_job = Some(job_hex.clone());
            status.last_error = None;
        });
        let outcome = prover.prove(&claimed.payload);
        let proof_error = outcome.as_ref().err().map(|error| match error {
            aleo_coordinator::ProvingFailure::Retryable(message)
            | aleo_coordinator::ProvingFailure::Permanent(message) => message.clone(),
        });
        let completed = match coordinator.lock() {
            Ok(mut service) => {
                service.complete_prover(job_id, &claimed.lease.fence, outcome, unix_seconds())
            }
            Err(_) => {
                update_worker(&workers, index, |status| {
                    status.state = "failed".into();
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some("coordinator mutex is poisoned".into());
                });
                return;
            }
        };
        update_worker(&workers, index, |status| match completed {
            Ok(()) => {
                status.state = "idle".into();
                if let Some(error) = proof_error {
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some(error);
                } else {
                    status.completed = status.completed.saturating_add(1);
                }
            }
            Err(error) => {
                status.state = "backoff".into();
                status.failed = status.failed.saturating_add(1);
                status.last_error = Some(error.to_string());
            }
        });
    }
    update_worker(&workers, index, |status| status.state = "stopped".into());
}

fn spawn_submission_worker<N: Network + Send + Sync + 'static>(
    config: ExecutionConfig,
    inclusion_observer_rpc_url: Option<String>,
    coordinator: Arc<Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>>,
    registry: AuthenticatedDeploymentRegistry,
    status: Arc<RwLock<SubmissionWorkerStatus>>,
    shutdown: Arc<AtomicBool>,
    game: Arc<Mutex<GameStore>>,
    network_name: &'static str,
) -> Result<(), ServerError> {
    let signer = LeoCliExecutionSigner::<N>::new(
        &config.leo_bin,
        config.private_key,
        network_name,
        &config.rpc_url,
        config.priority_fee_microcredits,
    )
    .map_err(|error| ServerError::ProvingConfig(error.to_string()))?;
    let rpc = ExplorerAleoRpc::<N>::new_with_inclusion_observer(
        &config.rpc_url,
        inclusion_observer_rpc_url.as_deref(),
        network_name,
        config.minimum_confirmations,
    )
    .map_err(|error| ServerError::ProvingConfig(error.to_string()))?;
    thread::Builder::new()
        .name("zgame-aleo-submission".into())
        .spawn(move || {
            run_submission_worker(
                signer,
                rpc,
                coordinator,
                status,
                shutdown,
                game,
                registry,
                if network_name == "testnet" {
                    AleoNetwork::Testnet
                } else {
                    AleoNetwork::Mainnet
                },
                config.poll_interval,
            );
        })
        .map(|_| ())
        .map_err(ServerError::Io)
}

fn run_submission_worker<N: Network>(
    mut signer: LeoCliExecutionSigner<N>,
    mut rpc: ExplorerAleoRpc<N>,
    coordinator: Arc<Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>>,
    status: Arc<RwLock<SubmissionWorkerStatus>>,
    shutdown: Arc<AtomicBool>,
    game: Arc<Mutex<GameStore>>,
    registry: AuthenticatedDeploymentRegistry,
    network: AleoNetwork,
    poll_interval: Duration,
) {
    update_submission(&status, |status| status.state = "idle".into());
    while !shutdown.load(Ordering::Acquire) {
        let prepared = match coordinator.lock() {
            Ok(service) => service
                .prepared_job_ids()
                .into_iter()
                .next()
                .and_then(|job_id| {
                    service
                        .prepared_transaction(job_id)
                        .ok()
                        .map(|transaction| (job_id, transaction))
                }),
            Err(_) => {
                submission_lock_failed(&status);
                return;
            }
        };
        if let Some((job_id, transaction)) = prepared {
            let job_hex = hex::encode(job_id);
            update_submission(&status, |status| {
                status.state = "broadcasting".into();
                status.last_job = Some(job_hex);
                status.last_error = None;
            });
            let result = rpc.broadcast_exact(&transaction);
            let persisted = match coordinator.lock() {
                Ok(mut service) => service.record_broadcast_result(
                    job_id,
                    result.as_ref().err().cloned(),
                    unix_seconds(),
                ),
                Err(_) => {
                    submission_lock_failed(&status);
                    return;
                }
            };
            update_submission(&status, |status| match (result, persisted) {
                (Ok(()), Ok(())) => {
                    status.state = "idle".into();
                    status.broadcast = status.broadcast.saturating_add(1);
                    status.last_error = None;
                }
                (Err(error), Ok(())) => {
                    status.state = "backoff".into();
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some(error);
                }
                (_, Err(error)) => {
                    status.state = "failed".into();
                    status.failed = status.failed.saturating_add(1);
                    status.last_error = Some(error.to_string());
                }
            });
            thread::sleep(poll_interval);
            continue;
        }

        let submitted = match coordinator.lock() {
            Ok(service) => service.submitted_job_ids(),
            Err(_) => {
                submission_lock_failed(&status);
                return;
            }
        };
        let mut reconciled = false;
        for job_id in submitted {
            let prepared = match coordinator.lock() {
                Ok(service) => service.job(job_id).and_then(|job| {
                    let transaction_id = job.aleo_transaction_id?;
                    let request = service.execution_request(job_id).ok()?;
                    Some((transaction_id, job.pre_head.table_id, request))
                }),
                Err(_) => {
                    submission_lock_failed(&status);
                    return;
                }
            };
            let Some((transaction_id, table_id, request)) = prepared else {
                continue;
            };
            update_submission(&status, |status| {
                status.state = "confirming".into();
                status.last_job = Some(hex::encode(job_id));
                status.last_transaction = Some(transaction_id.clone());
                status.last_error = None;
            });
            match rpc.finalized_observation(&transaction_id, table_id, &request) {
                Ok(Some(observation)) => {
                    let result = match coordinator.lock() {
                        Ok(mut service) => {
                            service.reconcile_observation(job_id, &observation, unix_seconds())
                        }
                        Err(_) => {
                            submission_lock_failed(&status);
                            return;
                        }
                    };
                    let followup_error =
                        if matches!(result, Ok(aleo_finality::ReconcileOutcome::Finalized)) {
                            enqueue_confirmed_followup(
                                network,
                                &game,
                                &coordinator,
                                &registry,
                                job_id,
                            )
                            .err()
                        } else {
                            None
                        };
                    update_submission(&status, |status| match (result, followup_error) {
                        (Ok(_), None) => {
                            status.state = "idle".into();
                            status.finalized = status.finalized.saturating_add(1);
                            status.last_error = None;
                        }
                        (Ok(_), Some(error)) => {
                            status.state = "backoff".into();
                            status.failed = status.failed.saturating_add(1);
                            status.last_error = Some(error);
                        }
                        (Err(error), _) => {
                            status.state = "failed".into();
                            status.failed = status.failed.saturating_add(1);
                            status.last_error = Some(error.to_string());
                        }
                    });
                    reconciled = true;
                    break;
                }
                Ok(None) => {}
                Err(error) => {
                    update_submission(&status, |status| {
                        status.state = "backoff".into();
                        status.failed = status.failed.saturating_add(1);
                        status.last_error = Some(error);
                    });
                    reconciled = true;
                    break;
                }
            }
        }
        if reconciled {
            thread::sleep(poll_interval);
            continue;
        }

        let next = match coordinator.lock() {
            Ok(service) => service.next_execution_request(),
            Err(_) => {
                submission_lock_failed(&status);
                return;
            }
        };
        match next {
            Ok(Some((job_id, request))) => {
                update_submission(&status, |status| {
                    status.state = "signing".into();
                    status.last_job = Some(hex::encode(job_id));
                    status.last_error = None;
                });
                match signer.sign_exact(&request) {
                    Ok(transaction) => {
                        let transaction_id = transaction.transaction_id.clone();
                        let result = match coordinator.lock() {
                            Ok(mut service) => service.prepare_signed_submission(
                                job_id,
                                &request,
                                transaction,
                                unix_seconds(),
                            ),
                            Err(_) => {
                                submission_lock_failed(&status);
                                return;
                            }
                        };
                        update_submission(&status, |status| match result {
                            Ok(()) => {
                                status.state = "prepared".into();
                                status.prepared = status.prepared.saturating_add(1);
                                status.last_transaction = Some(transaction_id);
                                status.last_error = None;
                            }
                            Err(error) => {
                                status.state = "failed".into();
                                status.failed = status.failed.saturating_add(1);
                                status.last_error = Some(error.to_string());
                            }
                        });
                    }
                    Err(error) => update_submission(&status, |status| {
                        status.state = "backoff".into();
                        status.failed = status.failed.saturating_add(1);
                        status.last_error = Some(error);
                    }),
                }
            }
            Ok(None) => update_submission(&status, |status| status.state = "idle".into()),
            Err(error) => update_submission(&status, |status| {
                status.state = "backoff".into();
                status.failed = status.failed.saturating_add(1);
                status.last_error = Some(error.to_string());
            }),
        }
        thread::sleep(poll_interval);
    }
    update_submission(&status, |status| status.state = "stopped".into());
}

fn update_submission(
    status: &RwLock<SubmissionWorkerStatus>,
    update: impl FnOnce(&mut SubmissionWorkerStatus),
) {
    if let Ok(mut status) = status.write() {
        update(&mut status);
    }
}

fn submission_lock_failed(status: &RwLock<SubmissionWorkerStatus>) {
    update_submission(status, |status| {
        status.state = "failed".into();
        status.failed = status.failed.saturating_add(1);
        status.last_error = Some("coordinator mutex is poisoned".into());
    });
}

fn enqueue_confirmed_followup(
    network: AleoNetwork,
    game: &Mutex<GameStore>,
    coordinator: &Mutex<CoordinatorService<AuthenticatedDeploymentRegistry>>,
    registry: &AuthenticatedDeploymentRegistry,
    finalized_job_id: [u8; 32],
) -> Result<(), String> {
    let (job, table_status) = {
        let service = coordinator
            .lock()
            .map_err(|_| "coordinator mutex is poisoned".to_owned())?;
        let job = service
            .job(finalized_job_id)
            .ok_or_else(|| "finalized job disappeared".to_owned())?;
        let table_status = service
            .table_status(job.post_head.table_id)
            .map_err(|error| error.to_string())?;
        (job, table_status)
    };
    let finalized_height = job
        .finalized_block_height
        .ok_or_else(|| "finalized job has no Aleo block height".to_owned())?;
    if table_status.confirmed_head.logical != job.post_head {
        return Ok(());
    }
    let table_id = hex::encode(job.post_head.table_id);
    let (phase, nonce) = {
        let mut game = game
            .lock()
            .map_err(|_| "game state mutex is poisoned".to_owned())?;
        let nonce = game.next_nonce();
        let table = game
            .tables
            .get(&table_id)
            .ok_or_else(|| "finalized Aleo table is missing from game state".to_owned())?;
        let phase = match &table.phase {
            TablePhase::Ready(state) => ConfirmedFollowupPhase::Ready(state.clone()),
            TablePhase::Terminal(state) => ConfirmedFollowupPhase::Terminal(state.clone()),
            _ => return Ok(()),
        };
        (phase, nonce)
    };
    let (job_id, pre_head, admission, next_phase, next_deck) = match phase {
        ConfirmedFollowupPhase::Ready(ready) => {
            if ready.logical_head().map_err(|error| error.to_string())?
                != table_status.confirmed_head.logical
            {
                return Ok(());
            }
            let relation = if ready.is_rit() {
                RelationKind::ShowdownTerminalRit
            } else {
                RelationKind::ShowdownTerminal
            };
            let deployment = registry.relation(relation)?;
            let manifest = NativeField::from_bytes_le(&deployment.parent.manifest_digest)
                .map_err(|error| error.to_string())?;
            let prepared = ready
                .prepare_showdown_terminal(manifest)
                .map_err(|error| error.to_string())?;
            let job_id = opaque_digest(&[
                b"zgame-aleo/confirmed-followup-v1",
                table_id.as_bytes(),
                relation_name(relation).as_bytes(),
                &nonce.to_le_bytes(),
                &prepared.post_head.state_root,
            ]);
            let admission =
                build_showdown_terminal_admission(&prepared, &deployment, job_id, unix_seconds())
                    .map_err(|error| error.to_string())?;
            (
                job_id,
                prepared.pre_head,
                admission,
                TablePhase::Terminal(prepared.post_state),
                None,
            )
        }
        ConfirmedFollowupPhase::Terminal(terminal) => {
            if terminal.logical_head().map_err(|error| error.to_string())?
                != table_status.confirmed_head.logical
            {
                return Ok(());
            }
            let relation = RelationKind::NextHand;
            let deployment = registry.relation(relation)?;
            let manifest = NativeField::from_bytes_le(&deployment.parent.manifest_digest)
                .map_err(|error| error.to_string())?;
            let lineage = NativeField::from_u64(nonzero_hash_u64(&[
                b"zgame-aleo/next-hand-lineage-v1",
                table_id.as_bytes(),
                &terminal.global.hand_id.to_le_bytes(),
                &nonce.to_le_bytes(),
            ]));
            let next_deck = shuffled_deck();
            let prepared = terminal
                .prepare_next_hand(lineage, next_deck, manifest)
                .map_err(|error| error.to_string())?;
            let job_id = opaque_digest(&[
                b"zgame-aleo/confirmed-followup-v1",
                table_id.as_bytes(),
                relation_name(relation).as_bytes(),
                &nonce.to_le_bytes(),
                &prepared.post_head.state_root,
            ]);
            let admission =
                build_next_hand_admission(&prepared, &deployment, job_id, unix_seconds())
                    .map_err(|error| error.to_string())?;
            (
                job_id,
                prepared.pre_head,
                admission,
                TablePhase::Betting(prepared.post_state),
                Some(next_deck),
            )
        }
    };
    {
        let mut service = coordinator
            .lock()
            .map_err(|_| "coordinator mutex is poisoned".to_owned())?;
        match network {
            AleoNetwork::Testnet => service.admit_confirmed(
                admission,
                &SnarkVmActorAuthorizationVerifier::<TestnetV0>::new(),
                table_status.confirmed_head,
                finalized_height,
            ),
            AleoNetwork::Mainnet => service.admit_confirmed(
                admission,
                &SnarkVmActorAuthorizationVerifier::<MainnetV0>::new(),
                table_status.confirmed_head,
                finalized_height,
            ),
            AleoNetwork::Mock => return Ok(()),
        }
        .map_err(|error| error.to_string())?;
    }
    let mut game = game
        .lock()
        .map_err(|_| "game state mutex is poisoned".to_owned())?;
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| "Aleo table disappeared while staging followup".to_owned())?;
    let current = match &table.phase {
        TablePhase::Ready(state) => state.logical_head(),
        TablePhase::Terminal(state) => state.logical_head(),
        TablePhase::Betting(state) => state.logical_head(),
        TablePhase::Reveal(state) => state.logical_head(),
        TablePhase::Server(_) => {
            return Err("server gameplay has no Aleo logical head".into());
        }
    }
    .map_err(|error| error.to_string())?;
    if current != pre_head {
        return Err("game phase changed while staging confirmed followup".into());
    }
    table.phase = next_phase;
    if let Some(next_deck) = next_deck {
        table.deck = next_deck;
    }
    table.last_job = Some(hex::encode(job_id));
    game.persist()?;
    Ok(())
}

enum ConfirmedFollowupPhase {
    Ready(ShowdownReadyTableState),
    Terminal(TerminalTableState),
}

fn update_worker(
    workers: &RwLock<Vec<ProvingWorkerStatus>>,
    index: usize,
    update: impl FnOnce(&mut ProvingWorkerStatus),
) {
    if let Ok(mut workers) = workers.write()
        && let Some(status) = workers.get_mut(index)
    {
        update(status);
    }
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn relation_name(relation: RelationKind) -> &'static str {
    match relation {
        RelationKind::CheckContinue => "check_continue",
        RelationKind::CallContinue => "call_continue",
        RelationKind::RaiseContinue => "raise_continue",
        RelationKind::BetContinue => "bet_continue",
        RelationKind::FoldContinue => "fold_continue",
        RelationKind::CheckRoundAdvance => "check_round_advance",
        RelationKind::CallRoundAdvance => "call_round_advance",
        RelationKind::RevealComplete => "reveal_complete",
        RelationKind::ShowdownReady => "showdown_ready",
        RelationKind::ShowdownReadyRit => "showdown_ready_rit",
        RelationKind::ShowdownTerminal => "showdown_terminal",
        RelationKind::ShowdownTerminalRit => "showdown_terminal_rit",
        RelationKind::NextHand => "next_hand",
        RelationKind::FoldUncontestedTerminal => "fold_uncontested_terminal",
        RelationKind::BettingTimeoutContinue => "betting_timeout_continue",
        RelationKind::BettingTimeoutTerminal => "betting_timeout_terminal",
    }
}

#[derive(Debug, Deserialize)]
pub struct ChallengeRequest {
    pub address: String,
}

#[derive(Debug, Serialize)]
struct ErrorResponse {
    error: String,
}

#[derive(Debug)]
struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            message: message.into(),
        }
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            message: message.into(),
        }
    }

    fn conflict(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::CONFLICT,
            message: message.into(),
        }
    }

    fn unavailable(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::SERVICE_UNAVAILABLE,
            message: message.into(),
        }
    }

    fn internal(message: impl Into<String>) -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: message.into(),
        }
    }
}

impl From<AuthError> for ApiError {
    fn from(value: AuthError) -> Self {
        let status = match value {
            AuthError::InvalidAddress | AuthError::EmptyAudience | AuthError::WeakSecret => {
                StatusCode::BAD_REQUEST
            }
            AuthError::InvalidChallenge
            | AuthError::InvalidSignature
            | AuthError::InvalidSession
            | AuthError::ExpiredSession => StatusCode::UNAUTHORIZED,
            AuthError::Capacity | AuthError::Poisoned => StatusCode::SERVICE_UNAVAILABLE,
        };
        Self {
            status,
            message: value.to_string(),
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(ErrorResponse {
                error: self.message,
            }),
        )
            .into_response()
    }
}

pub fn router(config: &ServerConfig) -> Result<Router, ServerError> {
    router_with_state(config, AppState::new(config)?)
}

fn router_with_state(config: &ServerConfig, state: AppState) -> Result<Router, ServerError> {
    let origins = config
        .allowed_origin
        .split(',')
        .map(str::trim)
        .map(|origin| {
            origin
                .parse::<HeaderValue>()
                .map_err(|_| ServerError::AllowedOrigin(config.allowed_origin.clone()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/api/aleo/auth/challenge", post(create_challenge))
        .route("/api/aleo/auth/session", post(create_session))
        .route("/api/aleo/auth/me", get(current_session))
        .route("/api/aleo/relations", get(list_relations))
        .route("/api/aleo/proving", get(proving_status))
        .route("/api/aleo/tables", get(list_tables).post(create_table))
        .route("/api/aleo/tables/events", get(lobby_events))
        .route("/api/aleo/tables/:table_id", get(get_table))
        .route(
            "/api/aleo/tables/:table_id/buy-in/intents",
            post(create_buy_in_intent),
        )
        .route("/api/aleo/tables/:table_id/buy-in", post(buy_in))
        .route("/api/aleo/tables/:table_id/leave", post(leave_table))
        .route("/api/aleo/tables/:table_id/events", get(table_events))
        .route(
            "/api/aleo/tables/:table_id/creation",
            get(get_table_creation).post(submit_table_creation),
        )
        .route(
            "/api/aleo/tables/:table_id/creation/executor",
            post(submit_table_creation_by_executor),
        )
        .route(
            "/api/aleo/tables/:table_id/actions/preview",
            post(preview_action),
        )
        .route(
            "/api/aleo/tables/:table_id/actions/server",
            post(server_action),
        )
        .route(
            "/api/aleo/tables/:table_id/actions/submit",
            post(submit_action),
        )
        .route(
            "/api/aleo/tables/:table_id/actions/timeout",
            post(timeout_action),
        )
        .route("/api/aleo/tables/:table_id/settlement", get(get_settlement))
        .route(
            "/api/aleo/tables/:table_id/settlement/retry",
            post(retry_settlement),
        )
        .route("/api/aleo/jobs/:job_id", get(get_job))
        .with_state(state)
        .layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(origins))
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
                .allow_methods([Method::GET, Method::POST]),
        ))
}

pub async fn serve(config: ServerConfig) -> Result<(), ServerError> {
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(bind_addr = %config.bind_addr, network = ?config.network, "zgame Aleo server listening");
    let state = AppState::new(&config)?;
    let app = router_with_state(&config, state.clone())?;
    if config.gameplay_mode == GameplayMode::Server {
        initialize_fixed_lobby(&state);
        start_server_timeout_watchdog(state);
    }
    axum::serve(listener, app).await?;
    Ok(())
}

/// Keep six stable lobby slots alive across restarts. The native Aleo genesis
/// is created by the configured executor; player identities are intentionally
/// empty until wallets buy in to the Web2 server table.
fn initialize_fixed_lobby(state: &AppState) {
    let Some(server) = state.server_game.clone() else {
        return;
    };
    let occupied = server
        .table_refs()
        .ok()
        .map(|tables| {
            tables
                .into_iter()
                .filter_map(|table| table.lock().ok().and_then(|table| table.lobby_slot))
                .collect::<std::collections::HashSet<_>>()
        })
        .unwrap_or_default();
    let operator = state.table_operator.clone().unwrap_or_default();
    for slot in 1..=6u8 {
        if occupied.contains(&slot) {
            continue;
        }
        let nonce = server.next_nonce();
        let deck = shuffled_deck();
        let chain = if state.network == AleoNetwork::Mock {
            TableChainState::Mock
        } else {
            let Some(operator) = (!operator.is_empty()).then_some(operator.as_str()) else {
                tracing::error!(
                    slot,
                    "cannot initialize fixed table without executor address"
                );
                continue;
            };
            let placeholders = vec![operator.to_owned(); 3];
            let Ok(betting) = local_initial_table_with_deck_and_timeouts_and_buy_in(
                state.network,
                &placeholders,
                nonce,
                deck,
                state.betting_timeout_blocks,
                state.reveal_timeout_blocks,
                server_holdem::DEFAULT_BUY_IN,
            ) else {
                tracing::error!(slot, "failed to construct fixed table genesis state");
                continue;
            };
            let Ok((expected, call)) = table_creation_call(&betting, operator, nonce) else {
                tracing::error!(slot, "failed to construct fixed table genesis call");
                continue;
            };
            let id = match field_hex(betting.global.table_id) {
                Ok(id) => id,
                Err(error) => {
                    tracing::error!(slot, %error.message, "failed to encode fixed table ID");
                    continue;
                }
            };
            let phase = match server_holdem::ServerHoldemState::waiting(
                deck,
                1,
                0,
                [0; server_holdem::SEATS],
            ) {
                Ok(value) => value,
                Err(error) => {
                    tracing::error!(slot, %error, "failed to construct empty fixed table");
                    continue;
                }
            };
            let table = TableRecord {
                id: id.clone(),
                lobby_slot: Some(slot),
                players: vec![String::new(); server_holdem::SEATS],
                buy_in: server_holdem::DEFAULT_BUY_IN,
                buy_in_intents: Vec::new(),
                funding_transactions: Vec::new(),
                phase: TablePhase::Server(phase),
                deck,
                last_job: None,
                settlement: None,
                settlement_history: Vec::new(),
                pending_leave_mask: 0,
                leaves: Vec::new(),
                turn_started_at: unix_seconds(),
                chain: TableChainState::Prepared { expected, call },
            };
            if let Err(error) = server
                .insert_table(table)
                .and_then(|_| server.persist_table(&id).map_err(ApiError::internal))
            {
                tracing::error!(slot, %error.message, "failed to persist fixed table");
            }
            continue;
        };
        let id = opaque_id(&[b"zgame-fixed-table", &[slot], &nonce.to_le_bytes()]);
        let phase = match server_holdem::ServerHoldemState::waiting(
            deck,
            1,
            0,
            [0; server_holdem::SEATS],
        ) {
            Ok(value) => value,
            Err(error) => {
                tracing::error!(slot, %error, "failed to construct empty fixed table");
                continue;
            }
        };
        let table = TableRecord {
            id: id.clone(),
            lobby_slot: Some(slot),
            players: vec![String::new(); server_holdem::SEATS],
            buy_in: server_holdem::DEFAULT_BUY_IN,
            buy_in_intents: Vec::new(),
            funding_transactions: Vec::new(),
            phase: TablePhase::Server(phase),
            deck,
            last_job: None,
            settlement: None,
            settlement_history: Vec::new(),
            pending_leave_mask: 0,
            leaves: Vec::new(),
            turn_started_at: unix_seconds(),
            chain,
        };
        if let Err(error) = server
            .insert_table(table)
            .and_then(|_| server.persist_table(&id).map_err(ApiError::internal))
        {
            tracing::error!(slot, %error.message, "failed to persist fixed table");
        }
    }
    if state.network != AleoNetwork::Mock {
        start_fixed_lobby_executor(state.clone());
    }
}

fn start_fixed_lobby_executor(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(10));
        loop {
            ticker.tick().await;
            let Some(server) = state.server_game.clone() else {
                return;
            };
            let Ok(refs) = server.table_refs() else {
                continue;
            };
            for table_ref in refs {
                let status = table_ref
                    .lock()
                    .ok()
                    .map(|table| (table.id.clone(), table.chain.clone()));
                let Some((table_id, chain)) = status else {
                    continue;
                };
                match chain {
                    TableChainState::Prepared { call, .. } => {
                        let Some(execution) = state.table_creation_execution.clone() else {
                            continue;
                        };
                        let result = tokio::task::spawn_blocking(move || {
                            execute_table_creation_with_executor(state.network, execution, call)
                        })
                        .await;
                        match result {
                            Ok(Ok(transaction_id)) => {
                                if let Some(table_ref) = server.table(&table_id) {
                                    if let Ok(mut table) = table_ref.lock() {
                                        if let TableChainState::Prepared { expected, .. } =
                                            table.chain.clone()
                                        {
                                            table.chain = TableChainState::Submitted {
                                                expected,
                                                transaction_id,
                                            };
                                        }
                                    }
                                    let _ = server.persist_table(&table_id);
                                    state.events.publish(&table_id);
                                }
                            }
                            Ok(Err(error)) => {
                                tracing::warn!(%error.message, table_id, "fixed table executor submission failed; retrying")
                            }
                            Err(error) => {
                                tracing::warn!(%error, table_id, "fixed table executor task failed; retrying")
                            }
                        }
                    }
                    TableChainState::Submitted {
                        expected,
                        transaction_id,
                    } => {
                        match observe_table_creation(
                            &state,
                            &transaction_id,
                            expected.logical.table_id,
                        )
                        .await
                        {
                            Ok(Some(observation))
                                if observation.execution_status
                                    == AleoExecutionStatus::Accepted =>
                            {
                                if let Some(table_ref) = server.table(&table_id) {
                                    if let Ok(mut table) = table_ref.lock() {
                                        table.chain = TableChainState::Confirmed {
                                            transaction_id,
                                            block_height: observation.block_height,
                                        };
                                    }
                                    let _ = server.persist_table(&table_id);
                                    state.events.publish(&table_id);
                                }
                            }
                            Ok(Some(observation)) => {
                                tracing::warn!(table_id, status = ?observation.execution_status, "fixed table genesis was rejected")
                            }
                            Ok(None) => {}
                            Err(error) => {
                                tracing::debug!(table_id, %error.message, "fixed table genesis is not final yet")
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    });
}

async fn create_challenge(
    State(state): State<AppState>,
    Json(request): Json<ChallengeRequest>,
) -> Result<Json<ChallengeResponse>, ApiError> {
    Ok(Json(state.auth.challenge(&request.address)?))
}

async fn create_session(
    State(state): State<AppState>,
    Json(request): Json<SessionRequest>,
) -> Result<Json<SessionResponse>, ApiError> {
    Ok(Json(state.auth.create_session(request)?))
}

async fn current_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SessionClaims>, ApiError> {
    Ok(Json(authorize_headers(&state, &headers)?))
}

fn authorize_headers(state: &AppState, headers: &HeaderMap) -> Result<SessionClaims, ApiError> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .ok_or(AuthError::InvalidSession)?;
    Ok(state.auth.authorize(token)?)
}

fn authorize_websocket_protocol(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<SessionClaims, ApiError> {
    let token = headers
        .get("sec-websocket-protocol")
        .and_then(|value| value.to_str().ok())
        .and_then(|protocols| {
            protocols
                .split(',')
                .map(str::trim)
                .find(|protocol| *protocol != "zgame" && protocol.contains('.'))
        })
        .ok_or(AuthError::InvalidSession)?;
    Ok(state.auth.authorize(token)?)
}

#[derive(Debug, Serialize)]
pub struct RelationDescriptor {
    relation: String,
    parent_public_inputs: u16,
    overlay_public_inputs: Option<u16>,
    leo_program: &'static str,
    leo_function: &'static str,
    effect: &'static str,
    authority: &'static str,
    finality: String,
}

async fn list_relations() -> Json<Vec<RelationDescriptor>> {
    Json(
        relation_specs()
            .iter()
            .filter(|spec| PRODUCT_RELATIONS.contains(&spec.relation))
            .map(|spec| RelationDescriptor {
                relation: format!("{:?}", spec.relation),
                parent_public_inputs: spec.public_input_count,
                overlay_public_inputs: spec.overlay.map(|overlay| overlay.public_input_count),
                leo_program: spec.leo_program,
                leo_function: spec.leo_function,
                effect: match spec.effect_kind {
                    EffectKind::Continue => "continue",
                    EffectKind::RoundAdvance => "round_advance",
                    EffectKind::Terminal => "terminal",
                    EffectKind::NextHand => "next_hand",
                    EffectKind::ShowdownReady => "showdown_ready",
                },
                authority: match spec.authority_policy {
                    AuthorityPolicy::ActorSigner => "actor_signer",
                    AuthorityPolicy::TableOperator => "table_operator",
                    AuthorityPolicy::Permissionless => "permissionless",
                },
                finality: match spec.finality_policy {
                    FinalityPolicy::BoundedAsync => "bounded_async".into(),
                    FinalityPolicy::ConfirmedOnly(operation) => {
                        format!("confirmed_only:{operation:?}")
                    }
                },
            })
            .collect(),
    )
}

async fn proving_status(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<ProvingStatus>, ApiError> {
    authorize_headers(&state, &headers)?;
    Ok(Json(match &state.proving {
        Some(runtime) => runtime.status(),
        None => ProvingStatus {
            enabled: false,
            gameplay_mode: match state.gameplay_mode {
                GameplayMode::Server => "server",
                GameplayMode::Proof => "proof",
            },
            server_turn_timeout_seconds: (state.gameplay_mode == GameplayMode::Server)
                .then_some(state.server_turn_timeout_seconds),
            workers: Vec::new(),
            submission: None,
        },
    }))
}

#[derive(Debug, Deserialize)]
struct CreateTableRequest {
    #[serde(default)]
    players: Vec<String>,
    /// Optional stable lobby position. Legacy callers may omit it; such
    /// tables remain addressable but are excluded from the fixed lobby.
    lobby_slot: Option<u8>,
    /// Uniform starting stack for each seat.  A future custody adapter may
    /// replace this with per-player funding records; the game engine itself
    /// only consumes the validated amount.
    buy_in: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct BuyInRequest {
    amount: Option<u64>,
    intent_id: String,
    transaction_id: String,
}

#[derive(Debug, Deserialize)]
struct BuyInIntentRequest {
    amount: Option<u64>,
}

#[derive(Debug, Serialize)]
struct BuyInIntentResponse {
    intent_id: String,
    recipient: String,
    amount: u64,
    microcredits: u64,
    expires_at: u64,
}

#[derive(Debug, Serialize)]
struct BuyInResponse {
    /// `pending` means the wallet broadcast succeeded but Aleo has not yet
    /// finalized the exact public-credit transfer. The browser must poll with
    /// the same intent and transaction ID; it must not sign a second payment.
    status: &'static str,
    transaction_id: String,
    table: TableResponse,
}

#[derive(Debug, Deserialize)]
struct ActionRequest {
    kind: String,
    amount: Option<u64>,
}

#[derive(Debug, Deserialize)]
struct SubmitActionRequest {
    preview_id: String,
    signature: String,
}

#[derive(Debug, Deserialize)]
struct SubmitTableCreationRequest {
    transaction_id: String,
}

#[derive(Debug, Serialize)]
struct SeatResponse {
    seat: usize,
    address: String,
    stack: u64,
    bet: u64,
    total_bet: u64,
    folded: bool,
    all_in: bool,
    leaving: bool,
    left: bool,
}

#[derive(Debug, Serialize)]
struct TableResponse {
    id: String,
    lobby_slot: Option<u8>,
    phase: &'static str,
    hand_id: u32,
    call_seq: u32,
    street: u8,
    current_turn: Option<String>,
    current_bet: u64,
    min_raise: u64,
    pot: u64,
    /// Public community cards for server-side Hold'em. Card values use the
    /// canonical 0..51 encoding shared with the evaluator; 255 means absent.
    community: Vec<u8>,
    /// Only populated for the authenticated viewer's own seat. Never include
    /// another player's hole cards in lobby or spectator snapshots.
    hole_cards: Option<[u8; 2]>,
    seats: Vec<SeatResponse>,
    available_actions: Vec<&'static str>,
    last_job: Option<String>,
    chain_status: &'static str,
    creation_call: Option<AleoCallResponse>,
    settlement: Option<SettlementRecord>,
    leaves: Vec<LeaveRecord>,
    /// Unix time at which the current betting turn began. It is public only
    /// so browsers can render the server-side timeout countdown consistently.
    turn_started_at: u64,
    /// Terminal hands expose their next-hand admission deadline separately
    /// so clients can show the leave/next-hand intermission countdown.
    next_hand_at: Option<u64>,
}

#[derive(Debug, Serialize)]
struct SettlementResponse {
    table_id: String,
    settlement: Option<SettlementRecord>,
    settlements: Vec<SettlementRecord>,
}

#[derive(Debug, Serialize)]
struct LeaveResponse {
    table_id: String,
    leave: LeaveRecord,
    table: TableResponse,
}

#[derive(Debug, Serialize)]
struct TableCreationResponse {
    status: &'static str,
    transaction_id: Option<String>,
    block_height: Option<u32>,
    table: TableResponse,
}

#[derive(Debug, Serialize)]
struct ActionPreviewResponse {
    preview_id: String,
    relation: &'static str,
    message_hex: String,
    expires_at: u64,
}

#[derive(Debug, Serialize)]
struct SubmitActionResponse {
    /// Kept for API compatibility. In server gameplay this is an opaque local
    /// action receipt, never a coordinator or Varuna proof job identifier.
    job_id: String,
    status: String,
    table: TableResponse,
}

#[derive(Debug, Serialize)]
struct JobResponse {
    job_id: String,
    relation: String,
    status: String,
    error: Option<String>,
    transaction_id: Option<String>,
    finalized_block_height: Option<u32>,
}

/// Lobby payload intentionally contains the same public table shape as a
/// direct table lookup: it exposes only public seat/chip state, never hole
/// cards or the server's shuffled deck.
async fn list_tables(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<TableResponse>>, ApiError> {
    authorize_headers(&state, &headers)?;
    Ok(Json(table_snapshots(&state)?))
}

fn table_snapshots(state: &AppState) -> Result<Vec<TableResponse>, ApiError> {
    let mut tables = if let Some(server) = &state.server_game {
        server
            .table_refs()?
            .into_iter()
            .map(|table_ref| {
                let table = table_ref
                    .lock()
                    .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
                Ok((table.turn_started_at, table_response(&table)?))
            })
            .collect::<Result<Vec<_>, ApiError>>()?
    } else {
        let game = state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
        game.tables
            .values()
            .map(|table| Ok((table.turn_started_at, table_response(table)?)))
            .collect::<Result<Vec<_>, ApiError>>()?
    };
    // `turn_started_at` changes on every action, so the active or newest
    // tables appear first in the lobby without storing another index.
    tables.sort_by(|left, right| {
        right
            .0
            .cmp(&left.0)
            .then_with(|| left.1.id.cmp(&right.1.id))
    });
    Ok(tables.into_iter().map(|(_, table)| table).collect())
}

async fn create_table(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(mut request): Json<CreateTableRequest>,
) -> Result<Json<TableResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if request.players.is_empty() && state.network == AleoNetwork::Mock {
        request.players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
    }
    if request.players.len() != 3 {
        return Err(ApiError::bad_request(
            "the current Aleo-native local table requires exactly three players",
        ));
    }
    let mut players = request
        .players
        .iter()
        .map(|address| canonical_player(state.network, address))
        .collect::<Result<Vec<_>, _>>()?;
    players.sort();
    players.dedup();
    if players.len() != 3 || !players.contains(&claims.address) {
        return Err(ApiError::bad_request(
            "players must be unique and include the authenticated creator",
        ));
    }
    let buy_in = request.buy_in.unwrap_or(server_holdem::DEFAULT_BUY_IN);
    server_holdem::validate_buy_in(buy_in).map_err(ApiError::bad_request)?;
    if let Some(slot) = request.lobby_slot {
        if !(1..=6).contains(&slot) {
            return Err(ApiError::bad_request("lobby_slot must be between 1 and 6"));
        }
        let existing = if let Some(server) = &state.server_game {
            server
                .table_refs()
                .map_err(|error| ApiError::unavailable(error.message))?
                .into_iter()
                .filter_map(|table| {
                    table
                        .lock()
                        .ok()
                        .map(|table| table.lobby_slot == Some(slot))
                })
                .any(|occupied| occupied)
        } else {
            state
                .game
                .lock()
                .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?
                .tables
                .values()
                .any(|table| table.lobby_slot == Some(slot))
        };
        if existing {
            return Err(ApiError::conflict(
                "that fixed lobby table is already occupied",
            ));
        }
    }
    let nonce = if let Some(server) = &state.server_game {
        server.next_nonce()
    } else {
        state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?
            .next_nonce()
    };
    let deck = shuffled_deck();
    let betting = local_initial_table_with_deck_and_timeouts_and_buy_in(
        state.network,
        &players,
        nonce,
        deck,
        state.betting_timeout_blocks,
        state.reveal_timeout_blocks,
        buy_in,
    )?;
    let id = field_hex(betting.global.table_id)?;
    let chain = if state.network == AleoNetwork::Mock {
        TableChainState::Mock
    } else {
        let operator = state.table_operator.as_deref().unwrap_or(&claims.address);
        let (expected, call) = table_creation_call(&betting, operator, nonce)?;
        TableChainState::Prepared { expected, call }
    };
    let phase = if state.gameplay_mode == GameplayMode::Server {
        TablePhase::Server(
            server_holdem::ServerHoldemState::new(deck, [buy_in; server_holdem::SEATS], 1, 0)
                .map_err(ApiError::internal)?,
        )
    } else {
        TablePhase::Betting(betting)
    };
    let record = TableRecord {
        id: id.clone(),
        lobby_slot: request.lobby_slot,
        players,
        buy_in,
        buy_in_intents: Vec::new(),
        funding_transactions: Vec::new(),
        phase,
        deck,
        last_job: None,
        settlement: None,
        settlement_history: Vec::new(),
        pending_leave_mask: 0,
        leaves: Vec::new(),
        turn_started_at: unix_seconds(),
        chain,
    };
    let response = table_response_for(&record, Some(&claims.address))?;
    if let Some(server) = &state.server_game {
        server.insert_table(record)?;
        server.persist_table(&id).map_err(ApiError::internal)?;
    } else {
        let mut game = state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
        game.tables.insert(id.clone(), record);
        persist_game(&state, &game).map_err(ApiError::internal)?;
    }
    state.events.publish(&id);
    Ok(Json(response))
}

async fn get_table(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<TableResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    Ok(Json(table_snapshot_for(
        &state,
        &table_id,
        Some(&claims.address),
    )?))
}

/// Reserve an empty seat before a wallet broadcasts its public-credit
/// transfer. This prevents a user from paying into a table that becomes full
/// while their wallet waits for Aleo finality.
async fn create_buy_in_intent(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<BuyInIntentRequest>,
) -> Result<Json<BuyInIntentResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "buy-in is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let amount = request.amount.unwrap_or(server_holdem::DEFAULT_BUY_IN);
    server_holdem::validate_buy_in(amount).map_err(ApiError::bad_request)?;
    let microcredits = server_holdem::microcredits_for_chips(amount)
        .map_err(ApiError::bad_request)?;
    let recipient = state.table_operator.clone().ok_or_else(|| {
        ApiError::unavailable("Aleo custody operator is not configured")
    })?;
    let server = state
        .server_game
        .clone()
        .ok_or_else(|| ApiError::unavailable("server game store is unavailable"))?;
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let intent = {
        let mut table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !matches!(
            &table.chain,
            TableChainState::Mock | TableChainState::Confirmed { .. }
        ) {
            return Err(ApiError::conflict(
                "Aleo table creation has not finalized yet",
            ));
        }
        let now = unix_seconds();
        table.buy_in_intents.retain(|intent| intent.expires_at > now);
        if table
            .players
            .iter()
            .any(|address| address == &claims.address)
        {
            return Err(ApiError::conflict(
                "this wallet is already seated at the table",
            ));
        }
        if let Some(existing) = table
            .buy_in_intents
            .iter()
            .find(|intent| intent.address == claims.address)
            .cloned()
        {
            // Intent creation is deliberately idempotent. A wallet can reject
            // the first popup or a browser can retry the request after a
            // network timeout; neither case should strand the reserved seat
            // behind a 409 response.
            return Ok(Json(BuyInIntentResponse {
                intent_id: existing.id,
                recipient,
                amount: existing.amount,
                microcredits: server_holdem::microcredits_for_chips(existing.amount)
                    .map_err(ApiError::bad_request)?,
                expires_at: existing.expires_at,
            }));
        }
        let seat = table
            .players
            .iter()
            .position(String::is_empty)
            .ok_or_else(|| ApiError::conflict("all table seats are occupied"))?;
        let TablePhase::Server(current) = &table.phase else {
            return Err(ApiError::conflict(
                "table does not have a server-side Hold'em state",
            ));
        };
        let current = current.clone();
        if current.current_turn != server_holdem::NO_SEAT || current.pot != 0 {
            return Err(ApiError::conflict("buy-in is only available between hands"));
        }
        if current.seats[seat].stack != 0 {
            return Err(ApiError::conflict("the selected seat is still funded"));
        }
        let intent = BuyInIntent {
            id: random_buy_in_intent_id(),
            seat: seat as u8,
            address: claims.address.clone(),
            amount,
            expires_at: now.saturating_add(15 * 60),
        };
        table.buy_in_intents.push(intent.clone());
        intent
    };
    server
        .persist_table(&table_id)
        .map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    Ok(Json(BuyInIntentResponse {
        intent_id: intent.id,
        recipient,
        amount,
        microcredits,
        expires_at: intent.expires_at,
    }))
}

/// Admit a wallet into its reserved seat only after the exact public-credit
/// transfer is finalized. A submitted transaction never grants a poker stack.
async fn buy_in(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<BuyInRequest>,
) -> Result<Json<BuyInResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "buy-in is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let amount = request.amount.unwrap_or(server_holdem::DEFAULT_BUY_IN);
    server_holdem::validate_buy_in(amount).map_err(ApiError::bad_request)?;
    validate_transaction_id(state.network, &request.transaction_id)?;
    let microcredits = server_holdem::microcredits_for_chips(amount)
        .map_err(ApiError::bad_request)?;
    let recipient = state.table_operator.clone().ok_or_else(|| {
        ApiError::unavailable("Aleo custody operator is not configured")
    })?;
    let server = state
        .server_game
        .clone()
        .ok_or_else(|| ApiError::unavailable("server game store is unavailable"))?;
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let intent = {
        let table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        table
            .buy_in_intents
            .iter()
            .find(|intent| {
                intent.id == request.intent_id
                    && intent.address == claims.address
                    && intent.amount == amount
                    && intent.expires_at > unix_seconds()
            })
            .cloned()
            .ok_or_else(|| ApiError::conflict("buy-in intent is missing or expired"))?
    };
    match observe_public_credit_transfer(
        &state,
        &request.transaction_id,
        &claims.address,
        &recipient,
        microcredits,
    )
    .await?
    {
        PublicCreditTransferObservation::Pending => {
            let table = table_ref
                .lock()
                .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
            return Ok(Json(BuyInResponse {
                status: "pending",
                transaction_id: request.transaction_id,
                table: table_response_for(&table, Some(&claims.address))?,
            }));
        }
        PublicCreditTransferObservation::Rejected => {
            return Err(ApiError::bad_request(
                "the wallet buy-in transaction was rejected or aborted by Aleo",
            ));
        }
        PublicCreditTransferObservation::Accepted { block_height } => {
            // Server gameplay keeps its active tables outside `state.game`.
            // Reuse this otherwise idle mutex as a process-wide funding gate:
            // two concurrent requests must never consume one public transfer
            // into two different reserved seats.
            let _funding_guard = state
                .game
                .lock()
                .map_err(|_| ApiError::unavailable("buy-in funding gate is poisoned"))?;
            let already_used = server
                .table_refs()?
                .into_iter()
                .any(|candidate| {
                    candidate.lock().ok().is_some_and(|table| {
                        table
                            .funding_transactions
                            .iter()
                            .any(|funding| funding.transaction_id == request.transaction_id)
                    })
                });
            if already_used {
                return Err(ApiError::conflict(
                    "this public-credit transaction has already funded a table seat",
                ));
            }
            let snapshot = {
                let mut table = table_ref
                    .lock()
                    .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
                let intent_index = table
                    .buy_in_intents
                    .iter()
                    .position(|candidate| candidate.id == intent.id)
                    .ok_or_else(|| ApiError::conflict("buy-in intent is no longer active"))?;
                if table.players[usize::from(intent.seat)].is_empty()
                    && matches!(&table.chain, TableChainState::Mock | TableChainState::Confirmed { .. })
                {
                    let TablePhase::Server(current) = &table.phase else {
                        return Err(ApiError::conflict(
                            "table does not have a server-side Hold'em state",
                        ));
                    };
                    let current = current.clone();
                    if current.current_turn != server_holdem::NO_SEAT || current.pot != 0 {
                        return Err(ApiError::conflict("buy-in is only available between hands"));
                    }
                    let seat = usize::from(intent.seat);
                    if current.seats[seat].stack != 0 {
                        return Err(ApiError::conflict("the reserved seat is no longer available"));
                    }
                    let mut stacks = current.seats.map(|value| value.stack);
                    stacks[seat] = amount;
                    table.players[seat] = claims.address.clone();
                    table.leaves.retain(|leave| usize::from(leave.seat) != seat);
                    table.pending_leave_mask &= !(1u16 << seat);
                    let next = if stacks.iter().filter(|stack| **stack > 0).count() >= 2 {
                        server_holdem::ServerHoldemState::new(
                            shuffled_deck(),
                            stacks,
                            current.hand_id.max(1),
                            current.button,
                        )
                        .map_err(ApiError::internal)?
                    } else {
                        server_holdem::ServerHoldemState::waiting(
                            current.deck,
                            current.hand_id.max(1),
                            current.button,
                            stacks,
                        )
                        .map_err(ApiError::internal)?
                    };
                    table.deck = next.deck;
                    table.phase = TablePhase::Server(next);
                    table.turn_started_at = unix_seconds();
                    table.last_job = None;
                    table.buy_in_intents.swap_remove(intent_index);
                    table.funding_transactions.push(FundingRecord {
                        seat: intent.seat,
                        address: claims.address.clone(),
                        amount,
                        microcredits,
                        transaction_id: request.transaction_id.clone(),
                        block_height,
                    });
                    table_response_for(&table, Some(&claims.address))?
                } else {
                    return Err(ApiError::conflict("the reserved buy-in seat is no longer available"));
                }
            };
            server.persist_table(&table_id).map_err(ApiError::internal)?;
            state.events.publish(&table_id);
            Ok(Json(BuyInResponse {
                status: "funded",
                transaction_id: request.transaction_id,
                table: snapshot,
            }))
        }
    }
}

async fn leave_table(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<LeaveResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "leave/cash-out is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let server = state
        .server_game
        .clone()
        .ok_or_else(|| ApiError::unavailable("server game store is unavailable"))?;
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let (settlement_to_submit, leaves_to_submit, response, snapshot) = {
        let mut table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !matches!(
            &table.chain,
            TableChainState::Mock | TableChainState::Confirmed { .. }
        ) {
            return Err(ApiError::conflict(
                "Aleo table creation has not finalized yet",
            ));
        }
        let seat = table
            .players
            .iter()
            .position(|address| address == &claims.address)
            .ok_or_else(|| ApiError::conflict("only a seated player may leave this table"))?;
        if let Some(existing) = table
            .leaves
            .iter()
            .find(|leave| usize::from(leave.seat) == seat)
            .cloned()
        {
            let table_view = table_response_for(&table, Some(&claims.address))?;
            return Ok(Json(LeaveResponse {
                table_id,
                leave: existing,
                table: table_view,
            }));
        }
        let server_state = match &table.phase {
            TablePhase::Server(value) => value.clone(),
            _ => {
                return Err(ApiError::conflict(
                    "table is not using server-side poker gameplay",
                ));
            }
        };
        let in_intermission =
            table.settlement.as_ref().is_some_and(|settlement| {
                settlement.hand_id.saturating_add(1) == server_state.hand_id
            }) && table.turn_started_at > unix_seconds();
        table.pending_leave_mask |= 1u16 << seat;
        table.leaves.push(LeaveRecord {
            seat: seat as u8,
            address: claims.address.clone(),
            requested_hand_id: server_state.hand_id,
            amount: None,
            status: LeaveStatus::Requested,
            transaction_id: None,
            error: None,
        });
        let transition = if in_intermission {
            // The next hand is already dealt locally, but its blinds remain
            // provisional until the admission deadline. Keep the state still
            // so a player can leave during the intermission without folding
            // the new hand or waiting for the Aleo executor.
            server_holdem::ServerTransition {
                state: server_state,
                settlement: None,
            }
        } else if server_state.current_turn == server_holdem::NO_SEAT && server_state.pot == 0 {
            // A table with fewer than two funded seats is waiting for buy-ins;
            // leaving is an immediate local cash-out and must free the seat.
            let mut waiting = server_state;
            let amount = waiting.seats[seat].stack;
            waiting.seats[seat].stack = 0;
            waiting.seats[seat].folded = true;
            if let Some(leave) = table
                .leaves
                .iter_mut()
                .find(|leave| usize::from(leave.seat) == seat)
            {
                leave.amount = Some(amount);
                leave.status = LeaveStatus::Ready;
            }
            table.players[seat].clear();
            server_holdem::ServerTransition {
                state: waiting,
                settlement: None,
            }
        } else if server_state.finished {
            // A terminal hand remains visible during the intermission. A
            // player leaving in this window can cash out immediately without
            // admitting the next hand or blocking the HTTP response on Aleo.
            let mut terminal = server_state;
            let seat_state = terminal.seats[seat];
            if seat_state.stack > 0 {
                if let Some(leave) = table
                    .leaves
                    .iter_mut()
                    .find(|leave| usize::from(leave.seat) == seat)
                {
                    leave.amount = Some(seat_state.stack);
                    leave.status = LeaveStatus::Ready;
                }
                terminal.seats[seat].stack = 0;
                terminal.seats[seat].folded = true;
            }
            server_holdem::ServerTransition {
                state: terminal,
                settlement: None,
            }
        } else {
            server_state
                .force_fold(seat as u8)
                .map_err(ApiError::internal)?
        };
        let settlement = transition.settlement.as_ref().map(server_settlement_record);
        let next_state = transition.state;
        table.deck = next_state.deck;
        let next_state_finished = next_state.finished;
        table.phase = TablePhase::Server(next_state);
        table.turn_started_at = if in_intermission {
            table.turn_started_at
        } else if settlement.is_some() {
            unix_seconds().saturating_add(SERVER_HAND_INTERMISSION_SECONDS)
        } else if !next_state_finished {
            unix_seconds()
        } else {
            table.turn_started_at
        };
        if let Some(settlement) = settlement.as_ref() {
            record_settlement(&mut table, settlement.clone());
            clear_settled_zero_stack_players(&mut table);
        }
        let leaves = prepare_leave_submissions(&mut table, state.settlement_execution.is_some());
        let leave = table
            .leaves
            .iter()
            .find(|leave| usize::from(leave.seat) == seat)
            .cloned()
            .ok_or_else(|| ApiError::internal("leave record disappeared"))?;
        let table_view = table_response_for(&table, Some(&claims.address))?;
        let snapshot = table.clone();
        (
            settlement,
            leaves,
            LeaveResponse {
                table_id: table_id.clone(),
                leave,
                table: table_view,
            },
            snapshot,
        )
    };
    server
        .persist_table_snapshot(snapshot)
        .map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    if let Some(settlement) = settlement_to_submit {
        schedule_server_settlement_submission(
            &state,
            Arc::clone(&server),
            table_id.clone(),
            settlement,
        );
    }
    for leave in leaves_to_submit {
        schedule_server_leave_submission(&state, Arc::clone(&server), table_id.clone(), leave);
    }
    Ok(Json(response))
}

/// Browser clients subscribe with their existing short-lived session token in
/// `Sec-WebSocket-Protocol` (`zgame`, then the token). Keeping that token out
/// of the URL prevents it being copied into request URLs, browser history, or
/// reverse-proxy access logs.
async fn table_events(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let claims = authorize_websocket_protocol(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    // Reject a stale/nonexistent table during the HTTP handshake rather than
    // leaving a WebSocket that can never emit a useful state snapshot.
    table_snapshot(&state, &table_id)?;
    Ok(websocket
        .protocols(["zgame"])
        .on_upgrade(move |socket| stream_table_events(socket, state, table_id, claims.address)))
}

async fn lobby_events(
    State(state): State<AppState>,
    headers: HeaderMap,
    websocket: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    authorize_websocket_protocol(&state, &headers)?;
    Ok(websocket
        .protocols(["zgame"])
        .on_upgrade(move |socket| stream_lobby_events(socket, state)))
}

#[derive(Serialize)]
struct TableUpdateEvent {
    event: &'static str,
    table: TableResponse,
    server_time: u64,
    server_turn_timeout_seconds: u64,
}

async fn stream_table_events(
    mut socket: WebSocket,
    state: AppState,
    table_id: String,
    viewer: String,
) {
    let mut updates = state.events.subscribe();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if send_table_event(&mut socket, &state, &table_id, &viewer, "connected")
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            update = updates.recv() => {
                match update {
                    Ok(changed) if changed == table_id => {
                        if send_table_event(&mut socket, &state, &table_id, &viewer, "table").await.is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(broadcast::error::RecvError::Lagged(_)) => {
                        if send_table_event(&mut socket, &state, &table_id, &viewer, "table").await.is_err() {
                            return;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
            _ = heartbeat.tick() => {
                let payload = serde_json::json!({
                    "event": "heartbeat",
                    "server_time": unix_seconds(),
                    "server_turn_timeout_seconds": state.server_turn_timeout_seconds,
                });
                if socket.send(Message::Text(payload.to_string().into())).await.is_err() {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Ping(payload))) => {
                    if socket.send(Message::Pong(payload)).await.is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            }
        }
    }
}

async fn send_table_event(
    socket: &mut WebSocket,
    state: &AppState,
    table_id: &str,
    viewer: &str,
    event: &'static str,
) -> Result<(), ()> {
    let table = table_snapshot_for(state, table_id, Some(viewer)).map_err(|error| {
        tracing::warn!(table_id, error = %error.message, "table event snapshot failed");
    })?;
    let payload = serde_json::to_string(&TableUpdateEvent {
        event,
        table,
        server_time: unix_seconds(),
        server_turn_timeout_seconds: state.server_turn_timeout_seconds,
    })
    .map_err(|error| {
        tracing::error!(table_id, %error, "serializing table WebSocket update failed");
    })?;
    socket
        .send(Message::Text(payload.into()))
        .await
        .map_err(|_| ())
}

async fn stream_lobby_events(mut socket: WebSocket, state: AppState) {
    let mut updates = state.events.subscribe();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if send_lobby_event(&mut socket, &state, "connected")
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            update = updates.recv() => match update {
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {
                    if send_lobby_event(&mut socket, &state, "lobby").await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            },
            _ = heartbeat.tick() => {
                let payload = serde_json::json!({ "event": "heartbeat", "server_time": unix_seconds() });
                if socket.send(Message::Text(payload.to_string().into())).await.is_err() {
                    return;
                }
            }
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Ping(payload))) => {
                    if socket.send(Message::Pong(payload)).await.is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                _ => {}
            }
        }
    }
}

async fn send_lobby_event(
    socket: &mut WebSocket,
    state: &AppState,
    event: &'static str,
) -> Result<(), ()> {
    let tables = table_snapshots(state).map_err(|error| {
        tracing::warn!(error = %error.message, "lobby event snapshot failed");
    })?;
    let payload = serde_json::json!({
        "event": event,
        "tables": tables,
        "server_time": unix_seconds(),
    });
    socket
        .send(Message::Text(payload.to_string().into()))
        .await
        .map_err(|_| ())
}

fn table_snapshot(state: &AppState, table_id: &str) -> Result<TableResponse, ApiError> {
    table_snapshot_for(state, table_id, None)
}

fn table_snapshot_for(
    state: &AppState,
    table_id: &str,
    viewer: Option<&str>,
) -> Result<TableResponse, ApiError> {
    if let Some(server) = &state.server_game {
        let table = server
            .table(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        let table = table
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        return table_response_for(&table, viewer);
    }
    let game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get(table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    table_response_for(table, viewer)
}

async fn submit_table_creation(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<SubmitTableCreationRequest>,
) -> Result<Json<TableCreationResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    validate_transaction_id(state.network, &request.transaction_id)?;
    if let Some(server) = &state.server_game {
        let table_ref = server
            .table(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        let response = {
            let mut table = table_ref
                .lock()
                .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
            if !table.players.contains(&claims.address) {
                return Err(ApiError::conflict(
                    "only a player at this table may report its creation transaction",
                ));
            }
            match &table.chain {
                TableChainState::Prepared { expected, .. } => {
                    table.chain = TableChainState::Submitted {
                        expected: *expected,
                        transaction_id: request.transaction_id,
                    };
                }
                TableChainState::Submitted { transaction_id, .. }
                    if transaction_id == &request.transaction_id => {}
                TableChainState::Confirmed { transaction_id, .. }
                    if transaction_id == &request.transaction_id => {}
                TableChainState::Mock => {
                    return Err(ApiError::conflict(
                        "mock tables do not accept Aleo creation transactions",
                    ));
                }
                _ => {
                    return Err(ApiError::conflict(
                        "table already has a different creation transaction",
                    ));
                }
            }
            table_creation_response(&table)?
        };
        server
            .persist_table(&table_id)
            .map_err(ApiError::internal)?;
        state.events.publish(&table_id);
        return Ok(Json(response));
    }
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    if !table.players.contains(&claims.address) {
        return Err(ApiError::conflict(
            "only a player at this table may report its creation transaction",
        ));
    }
    match &table.chain {
        TableChainState::Prepared { expected, .. } => {
            table.chain = TableChainState::Submitted {
                expected: *expected,
                transaction_id: request.transaction_id,
            };
        }
        TableChainState::Submitted { transaction_id, .. }
            if transaction_id == &request.transaction_id => {}
        TableChainState::Confirmed { transaction_id, .. }
            if transaction_id == &request.transaction_id => {}
        TableChainState::Mock => {
            return Err(ApiError::conflict(
                "mock tables do not accept Aleo creation transactions",
            ));
        }
        _ => {
            return Err(ApiError::conflict(
                "table already has a different creation transaction",
            ));
        }
    }
    let response = table_creation_response(table)?;
    persist_game(&state, &game).map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    Ok(Json(response))
}

/// Creates the permissionless table-genesis transaction with the configured
/// executor. Genesis deliberately has no player authority: players only sign
/// their own subsequent betting statements. Keeping this on the server avoids
/// relying on wallet extensions to parse a large private struct literal.
async fn submit_table_creation_by_executor(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<TableCreationResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    let execution = state.table_creation_execution.clone().ok_or_else(|| {
        ApiError::unavailable("the Aleo executor is not configured for table genesis")
    })?;
    let (expected, call) = if let Some(server) = &state.server_game {
        let table_ref = server
            .table(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        let table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !table.players.contains(&claims.address) {
            return Err(ApiError::conflict(
                "only a player at this table may create its genesis transaction",
            ));
        }
        match &table.chain {
            TableChainState::Prepared { expected, call } => (*expected, call.clone()),
            TableChainState::Submitted { .. } | TableChainState::Confirmed { .. } => {
                return Err(ApiError::conflict(
                    "table creation has already been submitted",
                ));
            }
            TableChainState::Mock => {
                return Err(ApiError::conflict(
                    "mock tables do not use the Aleo executor",
                ));
            }
        }
    } else {
        let game = state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
        let table = game
            .tables
            .get(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        if !table.players.contains(&claims.address) {
            return Err(ApiError::conflict(
                "only a player at this table may create its genesis transaction",
            ));
        }
        match &table.chain {
            TableChainState::Prepared { expected, call } => (*expected, call.clone()),
            TableChainState::Submitted { .. } | TableChainState::Confirmed { .. } => {
                return Err(ApiError::conflict(
                    "table creation has already been submitted",
                ));
            }
            TableChainState::Mock => {
                return Err(ApiError::conflict(
                    "mock tables do not use the Aleo executor",
                ));
            }
        }
    };
    let network = state.network;
    let transaction_id = tokio::task::spawn_blocking(move || {
        execute_table_creation_with_executor(network, execution, call)
    })
    .await
    .map_err(|error| ApiError::unavailable(format!("table genesis task failed: {error}")))??;

    if let Some(server) = &state.server_game {
        let table_ref = server
            .table(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        let response = {
            let mut table = table_ref
                .lock()
                .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
            match &table.chain {
                TableChainState::Prepared {
                    expected: current, ..
                } if current == &expected => {
                    table.chain = TableChainState::Submitted {
                        expected,
                        transaction_id,
                    };
                }
                TableChainState::Submitted { .. } | TableChainState::Confirmed { .. } => {
                    return Err(ApiError::conflict(
                        "table creation was submitted concurrently; refresh its status",
                    ));
                }
                _ => {
                    return Err(ApiError::conflict(
                        "table creation changed while being signed",
                    ));
                }
            }
            table_creation_response(&table)?
        };
        server
            .persist_table(&table_id)
            .map_err(ApiError::internal)?;
        state.events.publish(&table_id);
        return Ok(Json(response));
    }

    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    match &table.chain {
        TableChainState::Prepared {
            expected: current, ..
        } if current == &expected => {
            table.chain = TableChainState::Submitted {
                expected,
                transaction_id,
            };
        }
        TableChainState::Submitted { .. } | TableChainState::Confirmed { .. } => {
            return Err(ApiError::conflict(
                "table creation was submitted concurrently; refresh its status",
            ));
        }
        _ => {
            return Err(ApiError::conflict(
                "table creation changed while being signed",
            ));
        }
    }
    let response = table_creation_response(table)?;
    persist_game(&state, &game).map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    Ok(Json(response))
}

fn execute_table_creation_with_executor(
    network: AleoNetwork,
    execution: ExecutionConfig,
    call: AleoCallResponse,
) -> Result<String, ApiError> {
    macro_rules! execute {
        ($network:ty, $network_name:literal) => {{
            let signer = LeoCliExecutionSigner::<$network>::new(
                &execution.leo_bin,
                &execution.private_key,
                $network_name,
                &execution.rpc_url,
                execution.priority_fee_microcredits,
            )
            .map_err(|error| ApiError::unavailable(error.to_string()))?;
            let transaction = signer
                .sign_literal_execution(&call.program, &call.function, &call.inputs)
                .map_err(|error| ApiError::unavailable(error.to_string()))?;
            let transaction_id = transaction.transaction_id.clone();
            let mut rpc = ExplorerAleoRpc::<$network>::new(
                &execution.rpc_url,
                $network_name,
                execution.minimum_confirmations,
            )
            .map_err(|error| ApiError::unavailable(error.to_string()))?;
            rpc.broadcast_exact(&transaction.bytes)
                .map_err(ApiError::unavailable)?;
            Ok(transaction_id)
        }};
    }
    match network {
        AleoNetwork::Testnet => execute!(TestnetV0, "testnet"),
        AleoNetwork::Mainnet => execute!(MainnetV0, "mainnet"),
        AleoNetwork::Mock => Err(ApiError::conflict(
            "mock tables do not use the Aleo executor",
        )),
    }
}

async fn get_table_creation(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<TableCreationResponse>, ApiError> {
    authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    if let Some(server) = state.server_game.clone() {
        return get_table_creation_per_table(&state, server, table_id).await;
    }
    let pending = {
        let game = state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
        let table = game
            .tables
            .get(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        match &table.chain {
            TableChainState::Submitted {
                expected,
                transaction_id,
            } => Some((*expected, transaction_id.clone())),
            _ => None,
        }
    };
    if let Some((expected, transaction_id)) = pending {
        let observation =
            observe_table_creation(&state, &transaction_id, expected.logical.table_id).await?;
        if let Some(observation) = observation {
            if observation.execution_status != AleoExecutionStatus::Accepted {
                return Err(ApiError::conflict(format!(
                    "table creation transaction finalized as {:?}",
                    observation.execution_status
                )));
            }
            let expected_head = expected
                .finalized_at(observation.block_height)
                .map_err(|error| ApiError::internal(error.to_string()))?;
            if observation.table_head != Some(expected_head) {
                return Err(ApiError::conflict(
                    "finalized table creation differs from the prepared Aleo head",
                ));
            }
            if state.gameplay_mode == GameplayMode::Proof {
                let runtime = state.proving.as_ref().ok_or_else(|| {
                    ApiError::unavailable(
                        "authenticated deployment worker is required before confirming a Testnet table",
                    )
                })?;
                runtime
                    .coordinator
                    .lock()
                    .map_err(|_| ApiError::unavailable("coordinator lock is poisoned"))?
                    .register_table(expected_head)
                    .map_err(|error| ApiError::conflict(error.to_string()))?;
            }
            let mut game = state
                .game
                .lock()
                .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
            let table = game
                .tables
                .get_mut(&table_id)
                .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
            if matches!(
                &table.chain,
                TableChainState::Submitted { transaction_id: current, .. } if current == &transaction_id
            ) {
                table.chain = TableChainState::Confirmed {
                    transaction_id,
                    block_height: observation.block_height,
                };
            }
            persist_game(&state, &game).map_err(ApiError::internal)?;
        }
    }
    let game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    Ok(Json(table_creation_response(table)?))
}

async fn get_table_creation_per_table(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
) -> Result<Json<TableCreationResponse>, ApiError> {
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let pending = {
        let table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        match &table.chain {
            TableChainState::Submitted {
                expected,
                transaction_id,
            } => Some((*expected, transaction_id.clone())),
            _ => None,
        }
    };
    if let Some((expected, transaction_id)) = pending {
        let observation =
            observe_table_creation(state, &transaction_id, expected.logical.table_id).await?;
        if let Some(observation) = observation {
            if observation.execution_status != AleoExecutionStatus::Accepted {
                return Err(ApiError::conflict(format!(
                    "table creation transaction finalized as {:?}",
                    observation.execution_status
                )));
            }
            let expected_head = expected
                .finalized_at(observation.block_height)
                .map_err(|error| ApiError::internal(error.to_string()))?;
            if observation.table_head != Some(expected_head) {
                return Err(ApiError::conflict(
                    "finalized table creation differs from the prepared Aleo head",
                ));
            }
            {
                let mut table = table_ref
                    .lock()
                    .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
                if matches!(
                    &table.chain,
                    TableChainState::Submitted { transaction_id: current, .. }
                        if current == &transaction_id
                ) {
                    table.chain = TableChainState::Confirmed {
                        transaction_id,
                        block_height: observation.block_height,
                    };
                }
            }
            server
                .persist_table(&table_id)
                .map_err(ApiError::internal)?;
            state.events.publish(&table_id);
        }
    }
    let table = table_ref
        .lock()
        .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
    Ok(Json(table_creation_response(&table)?))
}

async fn preview_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ActionRequest>,
) -> Result<Json<ActionPreviewResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode == GameplayMode::Server {
        return Err(ApiError::conflict(
            "server gameplay does not create action previews or proofs",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let action = parse_action(&request)?;
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    game.previews
        .retain(|_, preview| preview.created_at.saturating_add(300) > unix_seconds());
    let (prepared, relation) = {
        let table = game
            .tables
            .get(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        if !matches!(
            &table.chain,
            TableChainState::Mock | TableChainState::Confirmed { .. }
        ) {
            return Err(ApiError::conflict(
                "Aleo table creation has not finalized yet",
            ));
        }
        let betting = match &table.phase {
            TablePhase::Betting(state) => state,
            TablePhase::Reveal(_) | TablePhase::Ready(_) | TablePhase::Terminal(_) => {
                return Err(ApiError::conflict(
                    "table is waiting for its permissionless reveal transition",
                ));
            }
            TablePhase::Server(_) => {
                return Err(ApiError::conflict(
                    "server gameplay does not create action previews",
                ));
            }
        };
        let actor = table
            .players
            .get(usize::from(betting.global.current_turn))
            .ok_or_else(|| ApiError::internal("current turn escapes the table seats"))?;
        if actor != &claims.address {
            return Err(ApiError::conflict(
                "the authenticated wallet is not on turn",
            ));
        }
        let probe = betting
            .prepare_action(action, NativeField::from_u64(1))
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let relation = prepared_relation(&probe);
        let manifest = relation_manifest(&state, relation)?;
        let prepared = betting
            .prepare_action(action, manifest)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
        (prepared, relation)
    };
    let statement = betting_action_statement(&prepared)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let message = match state.network {
        AleoNetwork::Testnet => actor_authorization_message::<TestnetV0>(&statement),
        AleoNetwork::Mainnet | AleoNetwork::Mock => {
            actor_authorization_message::<MainnetV0>(&statement)
        }
    }
    .map_err(|error| ApiError::internal(error.to_string()))?;
    let now = unix_seconds();
    let preview_id = opaque_id(&[
        b"zgame-aleo/action-preview-v1",
        table_id.as_bytes(),
        claims.address.as_bytes(),
        &game.next_nonce().to_le_bytes(),
        &message,
    ]);
    game.previews.insert(
        preview_id.clone(),
        StoredPreview {
            table_id,
            actor: claims.address,
            message: message.clone(),
            prepared,
            created_at: now,
        },
    );
    Ok(Json(ActionPreviewResponse {
        preview_id,
        relation: relation_name(relation),
        message_hex: hex::encode(message),
        expires_at: now.saturating_add(300),
    }))
}

/// Fast path for the configured server gameplay mode. Authentication still
/// identifies the wallet, but intermediate poker actions are not wallet
/// signatures and are not admitted to the Aleo proof coordinator.
async fn server_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ActionRequest>,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "server action endpoint is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let action = parse_server_action(&request)?;
    if let Some(server) = state.server_game.clone() {
        return server_action_per_table(&state, server, table_id, claims, request, action).await;
    }
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let nonce = game.next_nonce();
    let (job_id, relation, settlement_to_submit, response) = {
        let table = game
            .tables
            .get_mut(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        apply_server_action_to_table(
            table,
            &table_id,
            &claims.address,
            Some(&claims.address),
            action,
            &request,
            nonce,
            unix_seconds(),
        )?
    };
    game.mock_jobs.insert(
        job_id.clone(),
        StoredJob {
            relation,
            status: "finalized".into(),
            error: None,
        },
    );
    persist_game(&state, &game).map_err(ApiError::internal)?;
    drop(game);
    state.events.publish(&table_id);
    if let Some(settlement) = settlement_to_submit {
        schedule_settlement_submission(&state, table_id, settlement);
    }
    Ok(Json(SubmitActionResponse {
        job_id,
        status: "finalized".into(),
        table: response,
    }))
}

async fn server_action_per_table(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
    claims: SessionClaims,
    request: ActionRequest,
    action: server_holdem::ServerAction,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let nonce = server.next_nonce();
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let (job_id, _relation, settlement_to_submit, leaves_to_submit, response, snapshot) = {
        let mut table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        let result = apply_server_action_to_table(
            &mut table,
            &table_id,
            &claims.address,
            Some(&claims.address),
            action,
            &request,
            nonce,
            unix_seconds(),
        )?;
        let leaves = prepare_leave_submissions(&mut table, state.settlement_execution.is_some());
        let snapshot = table.clone();
        (result.0, result.1, result.2, leaves, result.3, snapshot)
    };
    server
        .persist_table_snapshot(snapshot)
        .map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    if let Some(settlement) = settlement_to_submit {
        schedule_server_settlement_submission(
            &state,
            Arc::clone(&server),
            table_id.clone(),
            settlement,
        );
    }
    for leave in leaves_to_submit {
        schedule_server_leave_submission(state, Arc::clone(&server), table_id.clone(), leave);
    }
    Ok(Json(SubmitActionResponse {
        job_id,
        status: "finalized".into(),
        table: response,
    }))
}

async fn submit_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<SubmitActionRequest>,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode == GameplayMode::Server {
        return Err(ApiError::conflict(
            "server gameplay uses /actions/server and never creates action proofs",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let preview = game
        .previews
        .remove(&request.preview_id)
        .ok_or_else(|| ApiError::conflict("action preview is missing, expired, or already used"))?;
    if preview.created_at.saturating_add(300) <= unix_seconds()
        || preview.table_id != table_id
        || preview.actor != claims.address
    {
        return Err(ApiError::conflict(
            "action preview does not match this table and wallet",
        ));
    }
    let relation = prepared_relation(&preview.prepared);
    let followup_nonce = game.next_nonce();
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let current_head = match &table.phase {
        TablePhase::Betting(value) => value
            .logical_head()
            .map_err(|error| ApiError::internal(error.to_string()))?,
        TablePhase::Reveal(_) | TablePhase::Ready(_) | TablePhase::Terminal(_) => {
            return Err(ApiError::conflict(
                "table has already left the betting phase",
            ));
        }
        TablePhase::Server(_) => {
            return Err(ApiError::conflict(
                "server gameplay does not accept signed Aleo actions",
            ));
        }
    };
    if current_head != prepared_pre_head(&preview.prepared) {
        return Err(ApiError::conflict(
            "table head changed after the action preview was issued",
        ));
    }
    let address_field = player_address_field(state.network, &claims.address)?;
    let signature =
        canonical_wallet_signature(state.network, &request.signature).map_err(ApiError::from)?;
    let authorization = ActorAuthorization {
        address: claims.address.clone(),
        address_field: field_digest(address_field)?,
        signature: signature.clone(),
    };
    match state.network {
        AleoNetwork::Mock => {
            if signature != mock_action_signature(&claims.address, &preview.message) {
                return Err(ApiError::bad_request(
                    "mock wallet action signature does not match the preview bytes",
                ));
            }
        }
        AleoNetwork::Testnet => verify_actor_authorization::<TestnetV0>(
            &authorization,
            &betting_action_statement(&preview.prepared)
                .map_err(|error| ApiError::internal(error.to_string()))?,
        )
        .map_err(|error| ApiError::bad_request(error.to_string()))?,
        AleoNetwork::Mainnet => verify_actor_authorization::<MainnetV0>(
            &authorization,
            &betting_action_statement(&preview.prepared)
                .map_err(|error| ApiError::internal(error.to_string()))?,
        )
        .map_err(|error| ApiError::bad_request(error.to_string()))?,
    }
    let job_digest = opaque_digest(&[
        b"zgame-aleo/proof-job-v1",
        table_id.as_bytes(),
        request.preview_id.as_bytes(),
        signature.as_bytes(),
    ]);
    let job_id = hex::encode(job_digest);
    if state.gameplay_mode == GameplayMode::Proof && state.network != AleoNetwork::Mock {
        let runtime = state.proving.as_ref().ok_or_else(|| {
            ApiError::unavailable("authenticated Testnet deployment worker is not configured")
        })?;
        let deployment = runtime
            .registry
            .relation(relation)
            .map_err(ApiError::unavailable)?;
        let admission = build_betting_action_admission(
            &preview.prepared,
            &deployment,
            authorization,
            job_digest,
            unix_seconds(),
        )
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
        let mut coordinator = runtime
            .coordinator
            .lock()
            .map_err(|_| ApiError::unavailable("coordinator lock is poisoned"))?;
        let confirmed = if relation.confirmed_operation().is_some() {
            let status = coordinator
                .table_status(current_head.table_id)
                .map_err(|error| ApiError::conflict(error.to_string()))?;
            if status.confirmed_head.logical != current_head
                || status.tentative_head != current_head
                || status.unresolved_jobs != 0
            {
                return Err(ApiError::conflict(
                    "terminal action must wait for the exact Aleo-confirmed table head",
                ));
            }
            let finalized_height = coordinator
                .job_for_post_head(current_head.table_id, current_head)
                .and_then(|job| job.finalized_block_height)
                .or_else(|| match &table.chain {
                    TableChainState::Confirmed { block_height, .. } => Some(*block_height),
                    _ => None,
                })
                .ok_or_else(|| {
                    ApiError::conflict("terminal action has no authenticated finalized height")
                })?;
            Some((status.confirmed_head, finalized_height))
        } else {
            None
        };
        match state.network {
            AleoNetwork::Testnet => match confirmed {
                Some((head, height)) => coordinator.admit_confirmed(
                    admission,
                    &SnarkVmActorAuthorizationVerifier::<TestnetV0>::new(),
                    head,
                    height,
                ),
                None => coordinator.admit_continue(
                    admission,
                    &SnarkVmActorAuthorizationVerifier::<TestnetV0>::new(),
                ),
            },
            AleoNetwork::Mainnet => match confirmed {
                Some((head, height)) => coordinator.admit_confirmed(
                    admission,
                    &SnarkVmActorAuthorizationVerifier::<MainnetV0>::new(),
                    head,
                    height,
                ),
                None => coordinator.admit_continue(
                    admission,
                    &SnarkVmActorAuthorizationVerifier::<MainnetV0>::new(),
                ),
            },
            AleoNetwork::Mock => unreachable!(),
        }
        .map_err(|error| ApiError::conflict(error.to_string()))?;
    }
    let server_transition = if state.gameplay_mode == GameplayMode::Server {
        Some(post_server_action(&state, &preview.prepared, table.deck)?)
    } else {
        None
    };
    table.phase = match server_transition {
        Some(transition) => {
            if let Some(settlement) = transition.settlement {
                record_settlement(table, settlement);
            }
            table.turn_started_at = unix_seconds();
            transition.phase
        }
        None => post_action_phase(&state, &preview.prepared, table.deck)?,
    };
    table.last_job = Some(job_id.clone());
    if state.gameplay_mode == GameplayMode::Proof
        && state.network != AleoNetwork::Mock
        && let Some(followup_job) = enqueue_bounded_followup(&state, table, followup_nonce)?
    {
        table.last_job = Some(followup_job);
    }
    let response = table_response(table)?;
    if state.gameplay_mode == GameplayMode::Server || state.network == AleoNetwork::Mock {
        game.mock_jobs.insert(
            job_id.clone(),
            StoredJob {
                relation,
                status: "finalized".into(),
                error: None,
            },
        );
    }
    persist_game(&state, &game).map_err(ApiError::internal)?;
    Ok(Json(SubmitActionResponse {
        job_id,
        status: if state.gameplay_mode == GameplayMode::Server || state.network == AleoNetwork::Mock
        {
            "finalized".into()
        } else {
            "accepted".into()
        },
        table: response,
    }))
}

async fn get_job(
    State(state): State<AppState>,
    Path(job_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<JobResponse>, ApiError> {
    authorize_headers(&state, &headers)?;
    if state.gameplay_mode == GameplayMode::Server {
        return Err(ApiError::not_found(
            "server gameplay actions are local receipts, not proof jobs",
        ));
    }
    if state.network == AleoNetwork::Mock {
        let game = state
            .game
            .lock()
            .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
        let job = game
            .mock_jobs
            .get(&job_id)
            .ok_or_else(|| ApiError::not_found("proof job was not found"))?;
        return Ok(Json(JobResponse {
            job_id,
            relation: relation_name(job.relation).into(),
            status: job.status.clone(),
            error: job.error.clone(),
            transaction_id: None,
            finalized_block_height: None,
        }));
    }
    let digest: [u8; 32] = hex::decode(&job_id)
        .map_err(|_| ApiError::bad_request("job ID must be hexadecimal"))?
        .try_into()
        .map_err(|_| ApiError::bad_request("job ID must contain 32 bytes"))?;
    let runtime = state.proving.as_ref().ok_or_else(|| {
        ApiError::unavailable("authenticated Testnet deployment worker is not configured")
    })?;
    let coordinator = runtime
        .coordinator
        .lock()
        .map_err(|_| ApiError::unavailable("coordinator lock is poisoned"))?;
    let job = coordinator
        .job(digest)
        .ok_or_else(|| ApiError::not_found("proof job was not found"))?;
    let relation = relation_specs()
        .iter()
        .find_map(|spec| {
            runtime
                .registry
                .relation(spec.relation)
                .ok()
                .filter(|deployment| {
                    deployment.parent.circuit_id == job.circuit_id
                        && deployment.parent.manifest_digest == job.manifest_digest
                })
                .map(|_| spec.relation)
        })
        .map(relation_name)
        .unwrap_or("unknown");
    Ok(Json(JobResponse {
        job_id,
        relation: relation.into(),
        status: format!("{:?}", job.status).to_ascii_lowercase(),
        error: job.error,
        transaction_id: job.aleo_transaction_id,
        finalized_block_height: job.finalized_block_height,
    }))
}

/// Returns the last completed hand settlement recorded by server gameplay.
/// In proof mode this endpoint deliberately does not fabricate an off-chain
/// settlement: the Aleo coordinator remains the source of finality.
async fn get_settlement(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<SettlementResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    if let Some(server) = &state.server_game {
        let table = server
            .table(&table_id)
            .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
        let table = table
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !table.players.contains(&claims.address) {
            return Err(ApiError::conflict(
                "only a player at this table may inspect its settlement",
            ));
        }
        return Ok(Json(settlement_response(&table_id, &table)));
    }
    let game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    if !table.players.contains(&claims.address) {
        return Err(ApiError::conflict(
            "only a player at this table may inspect its settlement",
        ));
    }
    Ok(Json(settlement_response(&table_id, table)))
}

fn settlement_response(table_id: &str, table: &TableRecord) -> SettlementResponse {
    let mut settlements = table.settlement_history.clone();
    if let Some(current) = table.settlement.clone() {
        settlements.push(current);
    }
    SettlementResponse {
        table_id: table_id.to_owned(),
        settlement: table.settlement.clone(),
        settlements,
    }
}

fn record_settlement(table: &mut TableRecord, settlement: SettlementRecord) {
    if table
        .settlement
        .as_ref()
        .is_some_and(|current| current.hand_id == settlement.hand_id)
    {
        table.settlement = Some(settlement);
        return;
    }
    if let Some(previous) = table.settlement.replace(settlement) {
        table.settlement_history.push(previous);
    }
}

fn settlement_for_hand_mut(table: &mut TableRecord, hand_id: u32) -> Option<&mut SettlementRecord> {
    if table
        .settlement
        .as_ref()
        .is_some_and(|settlement| settlement.hand_id == hand_id)
    {
        return table.settlement.as_mut();
    }
    table
        .settlement_history
        .iter_mut()
        .find(|settlement| settlement.hand_id == hand_id)
}

/// Retry a settlement that has not recorded an Aleo transaction yet.
///
/// A submitted receipt is deliberately never regenerated here: once a
/// transaction ID is durable, broadcasting another execution could charge a
/// second fee even if the first transaction is merely waiting for inclusion.
async fn retry_settlement(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<SettlementResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "settlement retry is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    if state.settlement_execution.is_none() {
        return Err(ApiError::unavailable(
            "the Aleo settlement executor is not configured",
        ));
    }
    if let Some(server) = state.server_game.clone() {
        return retry_settlement_per_table(&state, server, table_id, claims).await;
    }
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    if !table.players.contains(&claims.address) {
        return Err(ApiError::conflict(
            "only a player at this table may retry its settlement",
        ));
    }
    let settlement = table
        .settlement
        .as_mut()
        .ok_or_else(|| ApiError::not_found("the table has no settlement to retry"))?;
    if settlement.transaction_id.is_some()
        || matches!(
            settlement.status,
            SettlementStatus::Submitted | SettlementStatus::Confirmed
        )
    {
        return Err(ApiError::conflict(
            "settlement already has a submitted Aleo transaction",
        ));
    }
    if matches!(settlement.status, SettlementStatus::Pending) {
        return Err(ApiError::conflict(
            "settlement submission is already in progress",
        ));
    }
    settlement.status = SettlementStatus::Pending;
    settlement.error = None;
    let settlement_to_submit = settlement.clone();
    let response = SettlementResponse {
        table_id: table_id.clone(),
        settlement: Some(settlement.clone()),
        settlements: {
            let mut values = table.settlement_history.clone();
            if let Some(current) = table.settlement.clone() {
                values.push(current);
            }
            values
        },
    };
    persist_game(&state, &game).map_err(ApiError::internal)?;
    drop(game);
    state.events.publish(&table_id);
    schedule_settlement_submission(&state, table_id, settlement_to_submit);
    Ok(Json(response))
}

async fn retry_settlement_per_table(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
    claims: SessionClaims,
) -> Result<Json<SettlementResponse>, ApiError> {
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let settlement = {
        let mut table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !table.players.contains(&claims.address) {
            return Err(ApiError::conflict(
                "only a player at this table may retry its settlement",
            ));
        }
        let settlement = table
            .settlement
            .as_mut()
            .ok_or_else(|| ApiError::not_found("the table has no settlement to retry"))?;
        if settlement.transaction_id.is_some()
            || matches!(
                settlement.status,
                SettlementStatus::Submitted | SettlementStatus::Confirmed
            )
        {
            return Err(ApiError::conflict(
                "settlement already has a submitted Aleo transaction",
            ));
        }
        if matches!(settlement.status, SettlementStatus::Pending) {
            return Err(ApiError::conflict(
                "settlement submission is already in progress",
            ));
        }
        settlement.status = SettlementStatus::Pending;
        settlement.error = None;
        settlement.clone()
    };
    server
        .persist_table(&table_id)
        .map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    let response = SettlementResponse {
        table_id: table_id.clone(),
        settlement: Some(settlement.clone()),
        settlements: {
            let table = table_ref
                .lock()
                .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
            let mut values = table.settlement_history.clone();
            if let Some(current) = table.settlement.clone() {
                values.push(current);
            }
            values
        },
    };
    schedule_server_settlement_submission(state, server, table_id, settlement);
    Ok(Json(response))
}

/// Server gameplay has a wall-clock clock rather than an on-chain timeout.
/// Run it independently from connected browsers: a disconnected player must
/// never be able to freeze a table, and the websocket snapshots will publish
/// every resulting transition to the remaining players.
fn start_server_timeout_watchdog(state: AppState) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            match advance_expired_server_tables_once(&state, unix_seconds()) {
                Ok(advanced) if advanced > 0 => {
                    tracing::info!(advanced, "automatically advanced expired poker turn(s)");
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::error!(%error, "server timeout watchdog failed");
                }
            }
        }
    });
}

/// Fold every currently-expired turn once. Each table remains locked from the
/// deadline check through the action application, so a simultaneous player
/// action cannot be overwritten by the watchdog.
fn advance_expired_server_tables_once(state: &AppState, now: u64) -> Result<usize, String> {
    let Some(server) = state.server_game.clone() else {
        return Ok(0);
    };
    let table_refs = server.table_refs().map_err(|error| error.message)?;
    let mut advanced = 0usize;
    for table_ref in table_refs {
        let transition = {
            let mut table = table_ref
                .lock()
                .map_err(|_| "server table lock is poisoned".to_owned())?;
            if !matches!(
                &table.chain,
                TableChainState::Mock | TableChainState::Confirmed { .. }
            ) {
                None
            } else if let TablePhase::Server(value) = &table.phase {
                let hand_intermission = table.settlement.as_ref().is_some_and(|settlement| {
                    settlement.hand_id.saturating_add(1) == value.hand_id
                });
                if hand_intermission {
                    if now < table.turn_started_at {
                        continue;
                    }
                    let table_id = table.id.clone();
                    let mask = table.pending_leave_mask;
                    let (next_state, cashouts) = if mask == 0 {
                        (value.clone(), [0u64; server_holdem::SEATS])
                    } else {
                        value
                            .retire_after_hand(mask)
                            .map_err(|error| error.to_string())?
                    };
                    for leave in &mut table.leaves {
                        let index = usize::from(leave.seat);
                        if leave.amount.is_none() && mask & (1u16 << index) != 0 {
                            leave.amount = Some(cashouts[index]);
                            leave.status = LeaveStatus::Ready;
                            leave.error = None;
                        }
                    }
                    clear_settled_zero_stack_players(&mut table);
                    table.pending_leave_mask = 0;
                    table.settlement = None;
                    table.deck = next_state.deck;
                    table.phase = TablePhase::Server(next_state);
                    table.turn_started_at = now;
                    let leaves =
                        prepare_leave_submissions(&mut table, state.settlement_execution.is_some());
                    Some((table_id, None, leaves, table.clone()))
                } else if value.finished {
                    if value.seats.iter().filter(|seat| seat.stack > 0).count() < 2 {
                        let table_id = table.id.clone();
                        let finished_state = value.clone();
                        clear_settled_zero_stack_players(&mut table);
                        let stacks = finished_state.seats.map(|seat| seat.stack);
                        let waiting = server_holdem::ServerHoldemState::waiting(
                            finished_state.deck,
                            finished_state.hand_id,
                            finished_state.button,
                            stacks,
                        )
                        .map_err(|error| error.to_string())?;
                        table.pending_leave_mask = 0;
                        table.settlement = None;
                        table.deck = waiting.deck;
                        table.phase = TablePhase::Server(waiting);
                        table.turn_started_at = now;
                        Some((table_id, None, Vec::new(), table.clone()))
                    } else {
                        if now < table.turn_started_at {
                            continue;
                        }
                        let table_id = table.id.clone();
                        let mask = table.pending_leave_mask;
                        let (next_state, cashouts) = value
                            .retire_after_hand(mask)
                            .map_err(|error| error.to_string())?;
                        for leave in &mut table.leaves {
                            let index = usize::from(leave.seat);
                            if leave.amount.is_none() && mask & (1u16 << index) != 0 {
                                leave.amount = Some(cashouts[index]);
                                leave.status = LeaveStatus::Ready;
                                leave.error = None;
                            }
                        }
                        table.pending_leave_mask = 0;
                        table.deck = next_state.deck;
                        table.phase = TablePhase::Server(next_state.clone());
                        table.turn_started_at = now;
                        clear_settled_zero_stack_players(&mut table);
                        let leaves = prepare_leave_submissions(
                            &mut table,
                            state.settlement_execution.is_some(),
                        );
                        Some((table_id, None, leaves, table.clone()))
                    }
                } else {
                    if value.current_turn == server_holdem::NO_SEAT
                        || now
                            < table
                                .turn_started_at
                                .saturating_add(state.server_turn_timeout_seconds)
                    {
                        continue;
                    }
                    let current_turn = value.current_turn;
                    let Some(timeout_actor) = table
                        .players
                        .get(usize::from(current_turn))
                        .filter(|address| !address.is_empty())
                        .cloned()
                    else {
                        tracing::error!(table_id = %table.id, current_turn, "server table current turn escapes its players");
                        continue;
                    };
                    let table_id = table.id.clone();
                    let request = ActionRequest {
                        kind: "fold".into(),
                        amount: None,
                    };
                    let nonce = server.next_nonce();
                    let result = apply_server_action_to_table(
                        &mut table,
                        &table_id,
                        &timeout_actor,
                        None,
                        server_holdem::ServerAction::Fold,
                        &request,
                        nonce,
                        now,
                    )
                    .map_err(|error| error.message)?;
                    let leaves =
                        prepare_leave_submissions(&mut table, state.settlement_execution.is_some());
                    Some((table_id, result.2, leaves, table.clone()))
                }
            } else {
                continue;
            }
        };
        let Some((table_id, settlement, leaves, snapshot)) = transition else {
            continue;
        };
        server.persist_table_snapshot(snapshot)?;
        state.events.publish(&table_id);
        if let Some(settlement) = settlement {
            schedule_server_settlement_submission(
                state,
                Arc::clone(&server),
                table_id.clone(),
                settlement,
            );
        }
        for leave in leaves {
            schedule_server_leave_submission(state, Arc::clone(&server), table_id.clone(), leave);
        }
        advanced = advanced.saturating_add(1);
    }
    Ok(advanced)
}

/// Advances a stalled off-chain table by folding the player whose turn has
/// exceeded the configured server timeout. It never creates a proof, calls
/// the coordinator, or touches Aleo RPC.
async fn timeout_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
    if state.gameplay_mode != GameplayMode::Server {
        return Err(ApiError::conflict(
            "automatic timeout is available only in server gameplay mode",
        ));
    }
    let table_id = canonical_table_id(&table_id)?;
    if let Some(server) = state.server_game.clone() {
        return server_timeout_action(&state, server, table_id, claims).await;
    }
    let now = unix_seconds();
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let nonce = game.next_nonce();
    let table = game
        .tables
        .get_mut(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    if !table.players.contains(&claims.address) {
        return Err(ApiError::conflict(
            "only a player at this table may advance its timeout",
        ));
    }
    if !matches!(
        &table.chain,
        TableChainState::Mock | TableChainState::Confirmed { .. }
    ) {
        return Err(ApiError::conflict(
            "Aleo table creation has not finalized yet",
        ));
    }
    if now
        < table
            .turn_started_at
            .saturating_add(state.server_turn_timeout_seconds)
    {
        return Err(ApiError::conflict(
            "the current player is still within the turn timeout",
        ));
    }
    let current_turn = match &table.phase {
        TablePhase::Server(value) => value.current_turn,
        _ => {
            return Err(ApiError::conflict(
                "table is not waiting for a server-side betting action",
            ));
        }
    };
    let timeout_actor = table
        .players
        .get(usize::from(current_turn))
        .cloned()
        .ok_or_else(|| ApiError::internal("current turn escapes the table seats"))?;
    let request = ActionRequest {
        kind: "fold".into(),
        amount: None,
    };
    let (job_id, relation, settlement_to_submit, response) = apply_server_action_to_table(
        table,
        &table_id,
        &timeout_actor,
        Some(&claims.address),
        server_holdem::ServerAction::Fold,
        &request,
        nonce,
        now,
    )?;
    game.mock_jobs.insert(
        job_id.clone(),
        StoredJob {
            relation,
            status: "finalized".into(),
            error: None,
        },
    );
    persist_game(&state, &game).map_err(ApiError::internal)?;
    drop(game);
    state.events.publish(&table_id);
    if let Some(settlement) = settlement_to_submit {
        schedule_settlement_submission(&state, table_id, settlement);
    }
    Ok(Json(SubmitActionResponse {
        job_id,
        status: "finalized".into(),
        table: response,
    }))
}

async fn server_timeout_action(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
    claims: SessionClaims,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let now = unix_seconds();
    let nonce = server.next_nonce();
    let table_ref = server
        .table(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    let (job_id, _relation, settlement_to_submit, leaves_to_submit, response, snapshot) = {
        let mut table = table_ref
            .lock()
            .map_err(|_| ApiError::unavailable("server table lock is poisoned"))?;
        if !table.players.contains(&claims.address) {
            return Err(ApiError::conflict(
                "only a player at this table may advance its timeout",
            ));
        }
        if !matches!(
            &table.chain,
            TableChainState::Mock | TableChainState::Confirmed { .. }
        ) {
            return Err(ApiError::conflict(
                "Aleo table creation has not finalized yet",
            ));
        }
        if now
            < table
                .turn_started_at
                .saturating_add(state.server_turn_timeout_seconds)
        {
            return Err(ApiError::conflict(
                "the current player is still within the turn timeout",
            ));
        }
        let current_turn = match &table.phase {
            TablePhase::Server(value) => value.current_turn,
            _ => {
                return Err(ApiError::conflict(
                    "table is not waiting for a server-side betting action",
                ));
            }
        };
        let timeout_actor = table
            .players
            .get(usize::from(current_turn))
            .cloned()
            .ok_or_else(|| ApiError::internal("current turn escapes the table seats"))?;
        let request = ActionRequest {
            kind: "fold".into(),
            amount: None,
        };
        let result = apply_server_action_to_table(
            &mut table,
            &table_id,
            &timeout_actor,
            Some(&claims.address),
            server_holdem::ServerAction::Fold,
            &request,
            nonce,
            now,
        )?;
        let leaves = prepare_leave_submissions(&mut table, state.settlement_execution.is_some());
        let snapshot = table.clone();
        (result.0, result.1, result.2, leaves, result.3, snapshot)
    };
    server
        .persist_table_snapshot(snapshot)
        .map_err(ApiError::internal)?;
    state.events.publish(&table_id);
    if let Some(settlement) = settlement_to_submit {
        schedule_server_settlement_submission(
            state,
            Arc::clone(&server),
            table_id.clone(),
            settlement,
        );
    }
    for leave in leaves_to_submit {
        schedule_server_leave_submission(state, Arc::clone(&server), table_id.clone(), leave);
    }
    Ok(Json(SubmitActionResponse {
        job_id,
        status: "finalized".into(),
        table: response,
    }))
}

fn parse_action(request: &ActionRequest) -> Result<BettingAction, ApiError> {
    match request.kind.as_str() {
        "check" => Ok(BettingAction::Check),
        "call" => Ok(BettingAction::Call),
        "fold" => Ok(BettingAction::Fold),
        "bet" => request
            .amount
            .filter(|amount| *amount > 0)
            .map(|amount| BettingAction::Bet { amount })
            .ok_or_else(|| ApiError::bad_request("bet requires a positive amount")),
        "raise" => request
            .amount
            .filter(|amount| *amount > 0)
            .map(|target_total_bet| BettingAction::Raise { target_total_bet })
            .ok_or_else(|| ApiError::bad_request("raise requires a positive target total")),
        _ => Err(ApiError::bad_request(
            "action must be check, call, fold, bet, or raise",
        )),
    }
}

fn parse_server_action(request: &ActionRequest) -> Result<server_holdem::ServerAction, ApiError> {
    match request.kind.trim().to_ascii_lowercase().as_str() {
        "check" => Ok(server_holdem::ServerAction::Check),
        "call" => Ok(server_holdem::ServerAction::Call),
        "fold" => Ok(server_holdem::ServerAction::Fold),
        "bet" => Ok(server_holdem::ServerAction::Bet {
            amount: request
                .amount
                .ok_or_else(|| ApiError::bad_request("bet requires amount"))?,
        }),
        "raise" => Ok(server_holdem::ServerAction::Raise {
            target_total_bet: request
                .amount
                .ok_or_else(|| ApiError::bad_request("raise requires amount"))?,
        }),
        other => Err(ApiError::bad_request(format!("unsupported action {other}"))),
    }
}

fn server_action_relation(action: server_holdem::ServerAction) -> RelationKind {
    match action {
        server_holdem::ServerAction::Check => RelationKind::CheckContinue,
        server_holdem::ServerAction::Call => RelationKind::CallContinue,
        server_holdem::ServerAction::Fold => RelationKind::FoldContinue,
        server_holdem::ServerAction::Bet { .. } => RelationKind::BetContinue,
        server_holdem::ServerAction::Raise { .. } => RelationKind::RaiseContinue,
    }
}

fn server_settlement_record(value: &server_holdem::ServerSettlement) -> SettlementRecord {
    let mut payouts = [0u64; MAX_SEATS];
    payouts[..server_holdem::SEATS].copy_from_slice(&value.payouts);
    SettlementRecord {
        hand_id: value.hand_id,
        winner_mask: value.winner_mask,
        gross_pot: value.gross_pot,
        payouts,
        status: SettlementStatus::Pending,
        transaction_id: None,
        error: None,
    }
}

fn apply_server_action_to_table(
    table: &mut TableRecord,
    table_id: &str,
    actor: &str,
    viewer: Option<&str>,
    action: server_holdem::ServerAction,
    request: &ActionRequest,
    nonce: u64,
    now: u64,
) -> Result<
    (
        String,
        RelationKind,
        Option<SettlementRecord>,
        TableResponse,
    ),
    ApiError,
> {
    migrate_legacy_server_table(table);
    if !matches!(
        &table.chain,
        TableChainState::Mock | TableChainState::Confirmed { .. }
    ) {
        return Err(ApiError::conflict(
            "Aleo table creation has not finalized yet",
        ));
    }
    let TablePhase::Server(server_state) = &table.phase else {
        return Err(ApiError::conflict(
            "table does not have a server-side Hold'em state",
        ));
    };
    if table
        .settlement
        .as_ref()
        .is_some_and(|settlement| settlement.hand_id.saturating_add(1) == server_state.hand_id)
        && table.turn_started_at > now
    {
        return Err(ApiError::conflict("the next hand is not open yet"));
    }
    let current_turn = server_state.current_turn;
    let expected_actor = table
        .players
        .get(usize::from(current_turn))
        .filter(|address| !address.is_empty())
        .ok_or_else(|| ApiError::internal("current turn escapes the table seats"))?;
    if expected_actor != actor {
        return Err(ApiError::conflict(
            "the authenticated wallet is not on turn",
        ));
    }
    let relation = server_action_relation(action);
    let transition = server_state.apply(action).map_err(ApiError::bad_request)?;
    let job_id = hex::encode(opaque_digest(&[
        b"zgame-aleo/server-holdem-action-v1",
        table_id.as_bytes(),
        actor.as_bytes(),
        &nonce.to_le_bytes(),
        request.kind.as_bytes(),
        &request.amount.unwrap_or_default().to_le_bytes(),
    ]));
    let settlement = transition.settlement.as_ref().map(server_settlement_record);
    let next_state = transition.state;
    // Keep the terminal hand visible during a short intermission. Pending
    // departures are settled when the next hand is admitted by the watchdog.
    table.deck = next_state.deck;
    table.phase = TablePhase::Server(next_state);
    table.turn_started_at = if settlement.is_some() {
        now.saturating_add(SERVER_HAND_INTERMISSION_SECONDS)
    } else {
        now
    };
    // Server actions do not have an asynchronously progressing proof job.
    // Keep the proof-mode field empty so a restored UI can never resume
    // coordinator polling for a local action receipt.
    table.last_job = None;
    if let Some(value) = &settlement {
        record_settlement(table, value.clone());
        clear_settled_zero_stack_players(table);
    }
    let response = table_response_for(table, viewer)?;
    Ok((job_id, relation, settlement, response))
}

fn prepare_leave_submissions(
    table: &mut TableRecord,
    executor_configured: bool,
) -> Vec<LeaveRecord> {
    if !executor_configured {
        return Vec::new();
    }
    table
        .leaves
        .iter_mut()
        .filter_map(|leave| {
            if leave.status == LeaveStatus::Ready {
                if leave.amount == Some(0) {
                    // A zero-stack departure has nothing to transfer. Mark
                    // it locally complete and never spend an Aleo execution
                    // on a zero-value leave receipt.
                    leave.status = LeaveStatus::Confirmed;
                    return None;
                }
                if leave.amount.is_none() {
                    return None;
                }
                leave.status = LeaveStatus::Pending;
                Some(leave.clone())
            } else {
                None
            }
        })
        .collect()
}

fn prepared_relation(prepared: &PreparedBettingAction) -> RelationKind {
    match prepared {
        PreparedBettingAction::Continue(value) => value.relation,
        PreparedBettingAction::CheckRoundAdvance(value) => value.relation,
        PreparedBettingAction::CallRoundAdvance(value) => value.relation,
        PreparedBettingAction::FoldUncontestedTerminal(value) => value.relation,
    }
}

fn prepared_pre_head(prepared: &PreparedBettingAction) -> aleo_finality::LogicalHead {
    match prepared {
        PreparedBettingAction::Continue(value) => value.pre_head,
        PreparedBettingAction::CheckRoundAdvance(value) => value.pre_head,
        PreparedBettingAction::CallRoundAdvance(value) => value.pre_head,
        PreparedBettingAction::FoldUncontestedTerminal(value) => value.pre_head,
    }
}

fn relation_manifest(state: &AppState, relation: RelationKind) -> Result<NativeField, ApiError> {
    if let Some(runtime) = &state.proving {
        let deployment = runtime
            .registry
            .relation(relation)
            .map_err(ApiError::unavailable)?;
        return NativeField::from_bytes_le(&deployment.parent.manifest_digest)
            .map_err(|error| ApiError::internal(format!("decode manifest field: {error}")));
    }
    if state.network == AleoNetwork::Mock || state.gameplay_mode == GameplayMode::Server {
        return Ok(NativeField::from_u64(
            10_000 + u64::from(relation_tag(relation)),
        ));
    }
    Err(ApiError::unavailable(
        "authenticated deployment manifest is not configured",
    ))
}

fn relation_tag(relation: RelationKind) -> u8 {
    match relation {
        RelationKind::CheckContinue => 1,
        RelationKind::CallContinue => 2,
        RelationKind::RaiseContinue => 3,
        RelationKind::BetContinue => 4,
        RelationKind::FoldContinue => 5,
        RelationKind::CheckRoundAdvance => 6,
        RelationKind::CallRoundAdvance => 7,
        RelationKind::RevealComplete => 8,
        RelationKind::ShowdownReady => 9,
        RelationKind::ShowdownReadyRit => 10,
        RelationKind::ShowdownTerminal => 11,
        RelationKind::ShowdownTerminalRit => 12,
        RelationKind::NextHand => 13,
        RelationKind::FoldUncontestedTerminal => 14,
        RelationKind::BettingTimeoutContinue => 15,
        RelationKind::BettingTimeoutTerminal => 16,
    }
}

fn post_action_phase(
    state: &AppState,
    prepared: &PreparedBettingAction,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<TablePhase, ApiError> {
    match prepared {
        PreparedBettingAction::Continue(value) => Ok(TablePhase::Betting(value.post_state.clone())),
        PreparedBettingAction::CheckRoundAdvance(value) => {
            if state.network == AleoNetwork::Mock {
                resolve_mock_round(state, &value.post_state, deck)
            } else {
                Ok(TablePhase::Reveal(value.post_state.clone()))
            }
        }
        PreparedBettingAction::CallRoundAdvance(value) => {
            if state.network == AleoNetwork::Mock {
                resolve_mock_round(state, &value.post_state, deck)
            } else {
                Ok(TablePhase::Reveal(value.post_state.clone()))
            }
        }
        PreparedBettingAction::FoldUncontestedTerminal(value) => {
            if state.network == AleoNetwork::Mock {
                resolve_mock_terminal(state, &value.post_state, deck)
            } else {
                Ok(TablePhase::Terminal(value.post_state.clone()))
            }
        }
    }
}

/// Apply an already-authenticated player action entirely in the service.
///
/// `aleo-game` still supplies the canonical Hold'em transition checks and
/// chip-conservation rules, but no coordinator admission, proof job, RPC
/// observation, or transaction submission is performed here. Street changes
/// and showdown are resolved synchronously so the next player can act on the
/// same request/response round trip.
struct ServerTransition {
    phase: TablePhase,
    settlement: Option<SettlementRecord>,
}

fn post_server_action(
    state: &AppState,
    prepared: &PreparedBettingAction,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<ServerTransition, ApiError> {
    match prepared {
        PreparedBettingAction::Continue(value) => Ok(ServerTransition {
            phase: TablePhase::Betting(value.post_state.clone()),
            settlement: None,
        }),
        PreparedBettingAction::CheckRoundAdvance(value) => {
            resolve_server_round(state, &value.post_state, deck)
        }
        PreparedBettingAction::CallRoundAdvance(value) => {
            resolve_server_round(state, &value.post_state, deck)
        }
        PreparedBettingAction::FoldUncontestedTerminal(value) => {
            let winner_mask = 1u16 << value.public.winner_seat;
            resolve_server_terminal(
                state,
                &value.post_state,
                &value.witness.seats,
                winner_mask,
                value.public.gross_pot,
                deck,
            )
        }
    }
}

fn resolve_mock_terminal(
    state: &AppState,
    terminal: &TerminalTableState,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<TablePhase, ApiError> {
    Ok(resolve_server_terminal(
        state,
        terminal,
        &terminal.seats,
        0,
        terminal.global.pot,
        deck,
    )?
    .phase)
}

fn resolve_server_terminal(
    state: &AppState,
    terminal: &TerminalTableState,
    pre_seats: &[SeatOpening; MAX_SEATS],
    winner_mask: u16,
    gross_pot: u64,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<ServerTransition, ApiError> {
    let settlement = settlement_record(terminal, pre_seats, winner_mask, gross_pot);
    let next_manifest = relation_manifest(state, RelationKind::NextHand)?;
    let table_bytes = field_digest(terminal.global.table_id)?;
    let lineage = NativeField::from_u64(nonzero_hash_u64(&[
        b"zgame-aleo/mock-next-hand-lineage-v1",
        &table_bytes,
        &terminal.global.hand_id.to_le_bytes(),
    ]));
    let next = terminal
        .prepare_next_hand(lineage, deck, next_manifest)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(ServerTransition {
        phase: TablePhase::Betting(next.post_state),
        settlement: Some(settlement),
    })
}

fn enqueue_bounded_followup(
    state: &AppState,
    table: &mut TableRecord,
    nonce: u64,
) -> Result<Option<String>, ApiError> {
    let TablePhase::Reveal(reveal) = &table.phase else {
        return Ok(None);
    };
    let runtime = state.proving.as_ref().ok_or_else(|| {
        ApiError::unavailable("authenticated deployment worker is not configured")
    })?;
    let accepted_at = unix_seconds();
    let (relation, admission, next_phase) = if reveal.global.street < 5 {
        let relation = RelationKind::RevealComplete;
        let deployment = runtime
            .registry
            .relation(relation)
            .map_err(ApiError::unavailable)?;
        let manifest = NativeField::from_bytes_le(&deployment.parent.manifest_digest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let prepared = reveal
            .prepare_reveal_complete(table.deck, manifest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let job_id = permissionless_job_id(table, relation, nonce, prepared.post_head.state_root);
        let admission =
            build_reveal_complete_admission(&prepared, &deployment, job_id, accepted_at)
                .map_err(|error| ApiError::internal(error.to_string()))?;
        (
            relation,
            admission,
            TablePhase::Betting(prepared.post_state),
        )
    } else if reveal.global.street == 5 {
        let relation = if reveal.global.runout_count == 2 {
            RelationKind::ShowdownReadyRit
        } else {
            RelationKind::ShowdownReady
        };
        let deployment = runtime
            .registry
            .relation(relation)
            .map_err(ApiError::unavailable)?;
        let manifest = NativeField::from_bytes_le(&deployment.parent.manifest_digest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let prepared = reveal
            .prepare_showdown_ready(table.deck, manifest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        let job_id = permissionless_job_id(table, relation, nonce, prepared.post_head.state_root);
        let admission = build_showdown_ready_admission(&prepared, &deployment, job_id, accepted_at)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        (relation, admission, TablePhase::Ready(prepared.post_state))
    } else {
        return Err(ApiError::internal(
            "round advance produced an unsupported reveal street",
        ));
    };
    let mut coordinator = runtime
        .coordinator
        .lock()
        .map_err(|_| ApiError::unavailable("coordinator lock is poisoned"))?;
    match state.network {
        AleoNetwork::Testnet => coordinator.admit_continue(
            admission,
            &SnarkVmActorAuthorizationVerifier::<TestnetV0>::new(),
        ),
        AleoNetwork::Mainnet => coordinator.admit_continue(
            admission,
            &SnarkVmActorAuthorizationVerifier::<MainnetV0>::new(),
        ),
        AleoNetwork::Mock => unreachable!(),
    }
    .map_err(|error| ApiError::conflict(error.to_string()))?;
    table.phase = next_phase;
    Ok(Some(hex::encode(permissionless_job_id(
        table,
        relation,
        nonce,
        match &table.phase {
            TablePhase::Betting(state) => state.logical_head(),
            TablePhase::Ready(state) => state.logical_head(),
            _ => unreachable!(),
        }
        .map_err(|error| ApiError::internal(error.to_string()))?
        .state_root,
    ))))
}

fn permissionless_job_id(
    table: &TableRecord,
    relation: RelationKind,
    nonce: u64,
    post_state_root: [u8; 32],
) -> [u8; 32] {
    opaque_digest(&[
        b"zgame-aleo/permissionless-job-v1",
        table.id.as_bytes(),
        relation_name(relation).as_bytes(),
        &nonce.to_le_bytes(),
        &post_state_root,
    ])
}

fn resolve_mock_round(
    state: &AppState,
    reveal: &RevealTableState,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<TablePhase, ApiError> {
    Ok(resolve_server_round(state, reveal, deck)?.phase)
}

fn resolve_server_round(
    state: &AppState,
    reveal: &RevealTableState,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<ServerTransition, ApiError> {
    if reveal.global.street < 5 {
        let manifest = relation_manifest(state, RelationKind::RevealComplete)?;
        let revealed = reveal
            .prepare_reveal_complete(deck, manifest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        return Ok(ServerTransition {
            phase: TablePhase::Betting(revealed.post_state),
            settlement: None,
        });
    }
    if reveal.global.street != 5 {
        return Err(ApiError::internal(
            "round advance produced an unsupported Aleo reveal street",
        ));
    }
    let ready_manifest = relation_manifest(state, RelationKind::ShowdownReady)?;
    let ready = reveal
        .prepare_showdown_ready(deck, ready_manifest)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let terminal_relation = if ready.post_state.is_rit() {
        RelationKind::ShowdownTerminalRit
    } else {
        RelationKind::ShowdownTerminal
    };
    let terminal_manifest = relation_manifest(state, terminal_relation)?;
    let terminal = ready
        .post_state
        .prepare_showdown_terminal(terminal_manifest)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    resolve_server_terminal(
        state,
        &terminal.post_state,
        &ready.post_state.seats,
        terminal.public.winner_mask,
        terminal.public.gross_pot,
        deck,
    )
}

fn settlement_record(
    terminal: &TerminalTableState,
    pre_seats: &[SeatOpening; MAX_SEATS],
    winner_mask: u16,
    gross_pot: u64,
) -> SettlementRecord {
    let payouts = std::array::from_fn(|index| {
        terminal.seats[index]
            .stack
            .saturating_sub(pre_seats[index].stack)
    });
    SettlementRecord {
        hand_id: terminal.global.hand_id,
        winner_mask,
        gross_pot,
        payouts,
        // The receipt is submitted separately by the server executor. Until
        // that succeeds this record is explicitly pending, never an on-chain
        // finality claim.
        status: SettlementStatus::Pending,
        transaction_id: None,
        error: None,
    }
}

fn execute_settlement_with_executor(
    network: AleoNetwork,
    execution: ExecutionConfig,
    program: &str,
    table_id: &str,
    buy_in: u64,
    settlement: &SettlementRecord,
) -> Result<String, String> {
    let table_bytes =
        hex::decode(table_id).map_err(|_| "settlement table ID is not hexadecimal")?;
    let table_field = NativeField::from_bytes_le(&table_bytes)
        .map_err(|error| format!("decode settlement table ID: {error}"))?;
    let commitment = opaque_digest(&[
        b"zgame-aleo/server-settlement-v1",
        table_id.as_bytes(),
        &settlement.hand_id.to_le_bytes(),
        &settlement.winner_mask.to_le_bytes(),
        &settlement.gross_pot.to_le_bytes(),
        &buy_in.to_le_bytes(),
    ]);
    let nullifier = opaque_digest(&[
        b"zgame-aleo/server-settlement-nullifier-v1",
        table_id.as_bytes(),
        &settlement.hand_id.to_le_bytes(),
    ]);
    let settlement_key = opaque_digest(&[
        b"zgame-aleo/server-settlement-key-v1",
        table_id.as_bytes(),
        &settlement.hand_id.to_le_bytes(),
    ]);
    let inputs = vec![
        table_field.to_string(),
        format!("{}u32", settlement.hand_id),
        format!("{}u16", settlement.winner_mask),
        format!("{}u64", settlement.gross_pot),
        format!("{}u64", settlement.payouts[0]),
        format!("{}u64", settlement.payouts[1]),
        format!("{}u64", settlement.payouts[2]),
        field_from_digest_text(commitment).map_err(|error| error.message)?,
        field_from_digest_text(nullifier).map_err(|error| error.message)?,
        field_from_digest_text(settlement_key).map_err(|error| error.message)?,
    ];
    macro_rules! execute {
        ($network:ty, $name:literal) => {{
            let signer = LeoCliExecutionSigner::<$network>::new(
                &execution.leo_bin,
                &execution.private_key,
                $name,
                &execution.rpc_url,
                execution.priority_fee_microcredits,
            )
            .map_err(|error| error.to_string())?;
            let transaction = signer
                .sign_literal_execution(program, "settle_v1", &inputs)
                .map_err(|error| error.to_string())?;
            let transaction_id = transaction.transaction_id.clone();
            let mut rpc = ExplorerAleoRpc::<$network>::new(
                &execution.rpc_url,
                $name,
                execution.minimum_confirmations,
            )
            .map_err(|error| error.to_string())?;
            rpc.broadcast_exact(&transaction.bytes)?;
            Ok(transaction_id)
        }};
    }
    match network {
        AleoNetwork::Testnet => execute!(TestnetV0, "testnet"),
        AleoNetwork::Mainnet => execute!(MainnetV0, "mainnet"),
        AleoNetwork::Mock => Err("mock tables do not use the Aleo settlement executor".into()),
    }
}

/// Submit the one chain-facing receipt outside the request and game-state
/// locks. A terminal action has already advanced to the next hand locally, so
/// waiting for Leo/RPC here would make an otherwise normal poker action stall
/// every table sharing this process.
fn schedule_settlement_submission(
    state: &AppState,
    table_id: String,
    settlement: SettlementRecord,
) {
    let Some(execution) = state.settlement_execution.clone() else {
        return;
    };
    let network = state.network;
    let program = state.settlement_program.clone();
    let game = Arc::clone(&state.game);
    let snapshot_writer = state.snapshot_writer.clone();
    let events = state.events.clone();
    let buy_in = game
        .lock()
        .ok()
        .and_then(|store| store.tables.get(&table_id).map(|table| table.buy_in))
        .unwrap_or(server_holdem::DEFAULT_BUY_IN);
    tokio::spawn(async move {
        let settlement_for_execution = settlement.clone();
        let table_id_for_execution = table_id.clone();
        let result = tokio::task::spawn_blocking(move || {
            execute_settlement_with_executor(
                network,
                execution,
                &program,
                &table_id_for_execution,
                buy_in,
                &settlement_for_execution,
            )
        })
        .await
        .map_err(|error| format!("settlement task failed: {error}"))
        .and_then(|result| result);

        let Ok(mut store) = game.lock() else {
            tracing::error!(table_id = %table_id, "settlement completion could not lock game state");
            return;
        };
        let Some(table) = store.tables.get_mut(&table_id) else {
            tracing::warn!(table_id = %table_id, "settlement completion table disappeared");
            return;
        };
        let Some(current) = settlement_for_hand_mut(table, settlement.hand_id) else {
            tracing::warn!(table_id = %table_id, "settlement completion record disappeared");
            return;
        };
        // A retry or a newer hand may have replaced this record while the
        // executor was running. Never overwrite a newer/submitted receipt.
        if current.hand_id != settlement.hand_id
            || current.transaction_id.is_some()
            || !matches!(current.status, SettlementStatus::Pending)
        {
            return;
        }
        match result {
            Ok(transaction_id) => {
                current.status = SettlementStatus::Submitted;
                current.transaction_id = Some(transaction_id);
                current.error = None;
            }
            Err(error) => {
                current.status = SettlementStatus::Failed;
                current.error = Some(error);
            }
        }
        if let Some(writer) = &snapshot_writer {
            writer.submit(store.snapshot_payload());
        } else if let Err(error) = store.persist() {
            tracing::error!(table_id = %table_id, %error, "persist settlement completion failed");
        }
        drop(store);
        events.publish(&table_id);
    });
}

fn schedule_server_settlement_submission(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
    settlement: SettlementRecord,
) {
    let Some(execution) = state.settlement_execution.clone() else {
        return;
    };
    let network = state.network;
    let program = state.settlement_program.clone();
    let events = state.events.clone();
    let buy_in = server
        .table(&table_id)
        .and_then(|table| table.lock().ok().map(|table| table.buy_in))
        .unwrap_or(server_holdem::DEFAULT_BUY_IN);
    tokio::spawn(async move {
        let settlement_for_execution = settlement.clone();
        let table_id_for_execution = table_id.clone();
        let result = tokio::task::spawn_blocking(move || {
            execute_settlement_with_executor(
                network,
                execution,
                &program,
                &table_id_for_execution,
                buy_in,
                &settlement_for_execution,
            )
        })
        .await
        .map_err(|error| format!("settlement task failed: {error}"))
        .and_then(|result| result);
        let Some(table_ref) = server.table(&table_id) else {
            tracing::warn!(table_id = %table_id, "server settlement table disappeared");
            return;
        };
        let changed = {
            let Ok(mut table) = table_ref.lock() else {
                tracing::error!(table_id = %table_id, "server settlement table lock poisoned");
                return;
            };
            let Some(current) = settlement_for_hand_mut(&mut table, settlement.hand_id) else {
                tracing::warn!(table_id = %table_id, "server settlement record disappeared");
                return;
            };
            if current.hand_id != settlement.hand_id
                || current.transaction_id.is_some()
                || !matches!(current.status, SettlementStatus::Pending)
            {
                false
            } else {
                match result {
                    Ok(transaction_id) => {
                        current.status = SettlementStatus::Submitted;
                        current.transaction_id = Some(transaction_id);
                        current.error = None;
                    }
                    Err(error) => {
                        current.status = SettlementStatus::Failed;
                        current.error = Some(error);
                    }
                }
                true
            }
        };
        if changed && let Err(error) = server.persist_table(&table_id) {
            tracing::error!(table_id = %table_id, %error, "persist server settlement completion failed");
        }
        if changed {
            events.publish(&table_id);
        }
    });
}

fn execute_leave_with_executor(
    network: AleoNetwork,
    execution: ExecutionConfig,
    leave: &LeaveRecord,
) -> Result<String, String> {
    let amount = leave.amount.ok_or("leave amount is not finalized")?;
    let microcredits = server_holdem::microcredits_for_chips(amount)?;
    let inputs = vec![leave.address.clone(), format!("{microcredits}u64")];
    macro_rules! execute {
        ($network:ty, $name:literal) => {{
            let signer = LeoCliExecutionSigner::<$network>::new(
                &execution.leo_bin,
                &execution.private_key,
                $name,
                &execution.rpc_url,
                execution.priority_fee_microcredits,
            )
            .map_err(|error| error.to_string())?;
            let transaction = signer
                .sign_literal_execution("credits.aleo", "transfer_public", &inputs)
                .map_err(|error| error.to_string())?;
            let transaction_id = transaction.transaction_id.clone();
            let mut rpc = ExplorerAleoRpc::<$network>::new(
                &execution.rpc_url,
                $name,
                execution.minimum_confirmations,
            )
            .map_err(|error| error.to_string())?;
            rpc.broadcast_exact(&transaction.bytes)?;
            Ok(transaction_id)
        }};
    }
    match network {
        AleoNetwork::Testnet => execute!(TestnetV0, "testnet"),
        AleoNetwork::Mainnet => execute!(MainnetV0, "mainnet"),
        AleoNetwork::Mock => Err("mock tables do not submit Aleo leave receipts".into()),
    }
}

fn schedule_server_leave_submission(
    state: &AppState,
    server: Arc<ServerGameStore>,
    table_id: String,
    leave: LeaveRecord,
) {
    let Some(execution) = state.settlement_execution.clone() else {
        return;
    };
    let network = state.network;
    let events = state.events.clone();
    tokio::spawn(async move {
        let leave_for_execution = leave.clone();
        let result = tokio::task::spawn_blocking(move || {
            execute_leave_with_executor(
                network,
                execution,
                &leave_for_execution,
            )
        })
        .await
        .map_err(|error| format!("leave task failed: {error}"))
        .and_then(|result| result);
        let Some(table_ref) = server.table(&table_id) else {
            return;
        };
        let changed = {
            let Ok(mut table) = table_ref.lock() else {
                return;
            };
            let Some(current) = table.leaves.iter_mut().find(|current| {
                current.seat == leave.seat
                    && current.requested_hand_id == leave.requested_hand_id
                    && current.status == LeaveStatus::Pending
                    && current.transaction_id.is_none()
            }) else {
                return;
            };
            match result {
                Ok(transaction_id) => {
                    current.status = LeaveStatus::Submitted;
                    current.transaction_id = Some(transaction_id);
                    current.error = None;
                }
                Err(error) => {
                    current.status = LeaveStatus::Failed;
                    current.error = Some(error);
                }
            }
            true
        };
        if changed {
            if let Err(error) = server.persist_table(&table_id) {
                tracing::error!(table_id = %table_id, %error, "persist leave completion failed");
            }
            events.publish(&table_id);
        }
    });
}

fn table_response(table: &TableRecord) -> Result<TableResponse, ApiError> {
    let (chain_status, creation_call) = match &table.chain {
        TableChainState::Mock => ("mock", None),
        TableChainState::Prepared { call, .. } => ("prepared", Some(call.clone())),
        TableChainState::Submitted { .. } => ("submitted", None),
        TableChainState::Confirmed { .. } => ("confirmed", None),
    };
    let chain_ready = matches!(
        &table.chain,
        TableChainState::Mock | TableChainState::Confirmed { .. }
    );
    match &table.phase {
        TablePhase::Server(state) => Ok(TableResponse {
            id: table.id.clone(),
            lobby_slot: table.lobby_slot,
            phase: if state.finished {
                "terminal"
            } else if state.current_turn == server_holdem::NO_SEAT
                && state.pot == 0
                && state.seats.iter().filter(|seat| seat.stack > 0).count() < 2
            {
                "waiting"
            } else {
                "betting"
            },
            hand_id: state.hand_id,
            call_seq: state.call_seq,
            street: state.street,
            current_turn: if state.current_turn == server_holdem::NO_SEAT {
                None
            } else {
                table
                    .players
                    .get(usize::from(state.current_turn))
                    .filter(|address| !address.is_empty())
                    .cloned()
            },
            current_bet: state.current_bet,
            min_raise: state.min_raise,
            // ServerHoldemState::pot already includes every committed chip,
            // including the current street. Do not add seat bets again.
            pot: state.pot,
            community: state
                .community
                .iter()
                .copied()
                .filter(|card| *card != server_holdem::NO_CARD)
                .collect(),
            hole_cards: None,
            seats: table
                .players
                .iter()
                .enumerate()
                .map(|(index, address)| {
                    let seat = state.seats[index];
                    SeatResponse {
                        seat: index,
                        address: address.clone(),
                        stack: seat.stack,
                        bet: seat.bet,
                        total_bet: seat.total_bet,
                        folded: seat.folded,
                        all_in: seat.all_in,
                        leaving: table.pending_leave_mask & (1u16 << index) != 0,
                        left: table
                            .leaves
                            .iter()
                            .any(|leave| leave.seat as usize == index && leave.amount.is_some()),
                    }
                })
                .collect(),
            available_actions: if chain_ready {
                state.available_actions()
            } else {
                Vec::new()
            },
            last_job: table.last_job.clone(),
            chain_status,
            creation_call: creation_call.clone(),
            settlement: table.settlement.clone(),
            leaves: table.leaves.clone(),
            turn_started_at: table.turn_started_at,
            next_hand_at: (table.turn_started_at > unix_seconds()
                && ((state.finished
                    && state.seats.iter().filter(|seat| seat.stack > 0).count() >= 2)
                    || table.settlement.as_ref().is_some_and(|settlement| {
                        settlement.hand_id.saturating_add(1) == state.hand_id
                    })))
            .then_some(table.turn_started_at),
        }),
        TablePhase::Betting(state) => {
            let current_turn = table
                .players
                .get(usize::from(state.global.current_turn))
                .cloned();
            let candidates = [
                ("check", BettingAction::Check),
                ("call", BettingAction::Call),
                (
                    "raise",
                    BettingAction::Raise {
                        target_total_bet: state
                            .global
                            .current_bet
                            .saturating_add(state.global.min_raise),
                    },
                ),
                (
                    "bet",
                    BettingAction::Bet {
                        amount: state.global.min_raise,
                    },
                ),
                ("fold", BettingAction::Fold),
            ];
            let available_actions = if chain_ready {
                candidates
                    .into_iter()
                    .filter_map(|(label, action)| {
                        state
                            .prepare_action(action, NativeField::from_u64(1))
                            .ok()
                            .map(|_| label)
                    })
                    .collect()
            } else {
                Vec::new()
            };
            Ok(TableResponse {
                id: table.id.clone(),
                lobby_slot: table.lobby_slot,
                phase: "betting",
                hand_id: state.global.hand_id,
                call_seq: state.global.call_seq,
                street: state.global.street,
                current_turn,
                current_bet: state.global.current_bet,
                min_raise: state.global.min_raise,
                pot: state.global.pot.saturating_add(
                    state
                        .bets
                        .iter()
                        .take(usize::from(state.global.seat_capacity))
                        .sum::<u64>(),
                ),
                community: Vec::new(),
                hole_cards: None,
                seats: betting_seats(table, state),
                available_actions,
                last_job: table.last_job.clone(),
                chain_status,
                creation_call: creation_call.clone(),
                settlement: table.settlement.clone(),
                leaves: table.leaves.clone(),
                turn_started_at: table.turn_started_at,
                next_hand_at: None,
            })
        }
        TablePhase::Reveal(state) => Ok(TableResponse {
            id: table.id.clone(),
            lobby_slot: table.lobby_slot,
            phase: "reveal",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
            community: Vec::new(),
            hole_cards: None,
            seats: table
                .players
                .iter()
                .enumerate()
                .map(|(index, address)| {
                    let seat = state.seats[index];
                    SeatResponse {
                        seat: index,
                        address: address.clone(),
                        stack: seat.stack,
                        bet: seat.bet,
                        total_bet: seat.total_bet,
                        folded: seat.folded,
                        all_in: seat.all_in,
                        leaving: table.pending_leave_mask & (1u16 << index) != 0,
                        left: table
                            .leaves
                            .iter()
                            .any(|leave| leave.seat as usize == index && leave.amount.is_some()),
                    }
                })
                .collect(),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call: creation_call.clone(),
            settlement: table.settlement.clone(),
            leaves: table.leaves.clone(),
            turn_started_at: table.turn_started_at,
            next_hand_at: None,
        }),
        TablePhase::Ready(state) => Ok(TableResponse {
            id: table.id.clone(),
            lobby_slot: table.lobby_slot,
            phase: "showdown_ready",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
            community: Vec::new(),
            hole_cards: None,
            seats: response_seats(table, &state.seats),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call: creation_call.clone(),
            settlement: table.settlement.clone(),
            leaves: table.leaves.clone(),
            turn_started_at: table.turn_started_at,
            next_hand_at: None,
        }),
        TablePhase::Terminal(state) => Ok(TableResponse {
            id: table.id.clone(),
            lobby_slot: table.lobby_slot,
            phase: "terminal",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
            community: Vec::new(),
            hole_cards: None,
            seats: response_seats(table, &state.seats),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call,
            settlement: table.settlement.clone(),
            leaves: table.leaves.clone(),
            turn_started_at: table.turn_started_at,
            next_hand_at: None,
        }),
    }
}

fn table_response_for(
    table: &TableRecord,
    viewer: Option<&str>,
) -> Result<TableResponse, ApiError> {
    let mut response = table_response(table)?;
    let (Some(viewer), TablePhase::Server(state)) = (viewer, &table.phase) else {
        return Ok(response);
    };
    let Some(seat) = table.players.iter().position(|address| address == viewer) else {
        return Ok(response);
    };
    if !state.finished
        && state.hole_cards[seat]
            .iter()
            .all(|card| *card != server_holdem::NO_CARD)
    {
        response.hole_cards = Some(state.hole_cards[seat]);
    }
    Ok(response)
}

fn response_seats(table: &TableRecord, seats: &[SeatOpening; MAX_SEATS]) -> Vec<SeatResponse> {
    table
        .players
        .iter()
        .enumerate()
        .map(|(index, address)| {
            let seat = seats[index];
            SeatResponse {
                seat: index,
                address: address.clone(),
                stack: seat.stack,
                bet: seat.bet,
                total_bet: seat.total_bet,
                folded: seat.folded,
                all_in: seat.all_in,
                leaving: table.pending_leave_mask & (1u16 << index) != 0,
                left: table
                    .leaves
                    .iter()
                    .any(|leave| leave.seat as usize == index && leave.amount.is_some()),
            }
        })
        .collect()
}

fn table_creation_response(table: &TableRecord) -> Result<TableCreationResponse, ApiError> {
    let (status, transaction_id, block_height) = match &table.chain {
        TableChainState::Mock => ("confirmed", None, None),
        TableChainState::Prepared { .. } => ("prepared", None, None),
        TableChainState::Submitted { transaction_id, .. } => {
            ("submitted", Some(transaction_id.clone()), None)
        }
        TableChainState::Confirmed {
            transaction_id,
            block_height,
        } => (
            "confirmed",
            Some(transaction_id.clone()),
            Some(*block_height),
        ),
    };
    Ok(TableCreationResponse {
        status,
        transaction_id,
        block_height,
        table: table_response(table)?,
    })
}

fn betting_seats(table: &TableRecord, state: &BettingTableState) -> Vec<SeatResponse> {
    table
        .players
        .iter()
        .enumerate()
        .map(|(index, address)| {
            let seat = state.seats[index];
            SeatResponse {
                seat: index,
                address: address.clone(),
                stack: seat.stack,
                bet: seat.bet,
                total_bet: seat.total_bet,
                folded: seat.folded,
                all_in: seat.all_in,
                leaving: table.pending_leave_mask & (1u16 << index) != 0,
                left: table
                    .leaves
                    .iter()
                    .any(|leave| leave.seat as usize == index && leave.amount.is_some()),
            }
        })
        .collect()
}

fn table_creation_call(
    state: &BettingTableState,
    operator: &str,
    nonce: u64,
) -> Result<(ExpectedAleoHead, AleoCallResponse), ApiError> {
    let logical = state
        .logical_head()
        .map_err(|error| ApiError::internal(error.to_string()))?;
    if logical.call_seq != 0 {
        return Err(ApiError::internal(
            "new Aleo table must begin at call sequence zero",
        ));
    }
    let circuit_id = NativeField::from_u64(10_001);
    let manifest_digest = NativeField::from_u64(10_002);
    let nullifier = NativeField::from_u64(nonzero_hash_u64(&[
        b"zgame-aleo/table-genesis-nullifier-v1",
        &field_digest(state.global.table_id)?,
        operator.as_bytes(),
        &nonce.to_le_bytes(),
    ]));
    let fee_config_hash = hash_fee_config_native(&state.fee_config)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let expected = ExpectedAleoHead {
        logical,
        rules_commitment: field_digest(state.global.rules_root)?,
        fee_config_hash: field_digest(fee_config_hash)?,
        overlay_status: 0,
        overlay_action: 0,
        overlay_opening_root: [0; 32],
        timeout_blocks: state.rules.betting_timeout_blocks,
        circuit_id: field_digest(circuit_id)?,
        manifest_digest: field_digest(manifest_digest)?,
    };
    expected
        .validate()
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let input = format!(
        "{{ circuit_id: {circuit_id}, manifest_digest: {manifest_digest}, table_id: {}, operator: {operator}, hand_id: {}u32, pre_seq: 0u32, post_seq: 0u32, state_root: {}, lifecycle_root: {}, rules_commitment: {}, fee_config_hash: {fee_config_hash}, post_overlay_root: {}, timeout_blocks: {}u32, transition_commitment: {}, nullifier: {nullifier} }}",
        state.global.table_id,
        state.global.hand_id,
        field_from_digest_text(logical.state_root)?,
        field_from_digest_text(logical.lifecycle_root)?,
        state.global.rules_root,
        field_from_digest_text(logical.overlay_root)?,
        state.rules.betting_timeout_blocks,
        state.transition_commitment,
    );
    Ok((
        expected,
        AleoCallResponse {
            program: aleo_runtime::ALEO_STATE_PROGRAM.into(),
            function: "create_table_v1".into(),
            inputs: vec![input],
        },
    ))
}

fn field_from_digest_text(digest: [u8; 32]) -> Result<String, ApiError> {
    NativeField::from_bytes_le(&digest)
        .map(|field| field.to_string())
        .map_err(|error| ApiError::internal(format!("decode field digest: {error}")))
}

fn validate_transaction_id(network: AleoNetwork, transaction_id: &str) -> Result<(), ApiError> {
    let valid = match network {
        AleoNetwork::Testnet => {
            <TestnetV0 as Network>::TransactionID::from_str(transaction_id).is_ok()
        }
        AleoNetwork::Mainnet => {
            <MainnetV0 as Network>::TransactionID::from_str(transaction_id).is_ok()
        }
        AleoNetwork::Mock => false,
    };
    if valid {
        Ok(())
    } else {
        Err(ApiError::bad_request(
            "transaction_id must be a canonical Aleo at1 ID",
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PublicCreditTransferObservation {
    Pending,
    Rejected,
    Accepted { block_height: u32 },
}

fn random_buy_in_intent_id() -> String {
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Observe a wallet-created `credits.aleo/transfer_public` without treating a
/// broadcast ID as payment. The transaction must be final, canonical, paid by
/// the authenticated wallet with a public fee, and contain the exact custody
/// transfer requested by the buy-in intent.
async fn observe_public_credit_transfer(
    state: &AppState,
    transaction_id: &str,
    sender: &str,
    recipient: &str,
    microcredits: u64,
) -> Result<PublicCreditTransferObservation, ApiError> {
    let endpoint = state.rpc_url.clone();
    let network = match state.network {
        AleoNetwork::Testnet => "testnet",
        AleoNetwork::Mainnet => "mainnet",
        AleoNetwork::Mock => {
            return Err(ApiError::conflict(
                "mock wallets do not support public-credit buy-ins",
            ));
        }
    };
    let transaction_id = transaction_id.to_owned();
    let sender = sender.to_owned();
    let recipient = recipient.to_owned();
    let confirmations = state.minimum_confirmations;
    tokio::task::spawn_blocking(move || {
        observe_public_credit_transfer_blocking(
            &endpoint,
            network,
            confirmations,
            &transaction_id,
            &sender,
            &recipient,
            microcredits,
        )
    })
    .await
    .map_err(|error| ApiError::unavailable(format!("buy-in observer task failed: {error}")))?
    .map_err(ApiError::unavailable)
}

fn observe_public_credit_transfer_blocking(
    endpoint: &str,
    network: &str,
    minimum_confirmations: u32,
    transaction_id: &str,
    sender: &str,
    recipient: &str,
    microcredits: u64,
) -> Result<PublicCreditTransferObservation, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|error| error.to_string())?;
    let base = format!("{}/{network}", endpoint.trim_end_matches('/'));
    let get = |path: &str| -> Result<Option<serde_json::Value>, String> {
        let response = client
            .get(format!("{base}/{}", path.trim_start_matches('/')))
            .send()
            .map_err(|error| error.to_string())?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let status = response.status();
        let body = response.text().map_err(|error| error.to_string())?;
        if !status.is_success() {
            return Err(format!("Aleo GET {path} failed ({status}): {body}"));
        }
        serde_json::from_str(&body)
            .or_else(|_| Ok(serde_json::Value::String(body.trim().to_owned())))
            .map(Some)
            .map_err(|error: serde_json::Error| error.to_string())
    };
    let Some(block_hash_value) = get(&format!("find/blockHash/{transaction_id}"))? else {
        return Ok(PublicCreditTransferObservation::Pending);
    };
    if block_hash_value.is_null() {
        return Ok(PublicCreditTransferObservation::Pending);
    }
    let Some(block_hash) = block_hash_value.as_str().map(str::to_owned) else {
        return Err("Aleo buy-in block hash response is malformed".into());
    };
    if block_hash.is_empty() || block_hash == "null" {
        return Ok(PublicCreditTransferObservation::Pending);
    }
    let Some(block) = get(&format!("block/{block_hash}"))? else {
        return Ok(PublicCreditTransferObservation::Pending);
    };
    let height = block
        .pointer("/header/metadata/height")
        .and_then(serde_json::Value::as_u64)
        .ok_or("Aleo buy-in block height is missing")?;
    let height = u32::try_from(height).map_err(|_| "Aleo buy-in block height overflows u32")?;
    let latest = get("latest/height")?
        .and_then(|value| match value {
            serde_json::Value::Number(number) => number.as_u64(),
            serde_json::Value::String(text) => text.trim_matches('"').parse().ok(),
            _ => None,
        })
        .ok_or("Aleo latest height is missing")?;
    let depth = latest
        .checked_sub(u64::from(height))
        .and_then(|distance| distance.checked_add(1))
        .ok_or("Aleo buy-in confirmation depth is invalid")?;
    if depth < u64::from(minimum_confirmations) {
        return Ok(PublicCreditTransferObservation::Pending);
    }
    let Some(canonical) = get(&format!("block/{height}"))? else {
        return Ok(PublicCreditTransferObservation::Pending);
    };
    if canonical.get("block_hash").and_then(serde_json::Value::as_str) != Some(&block_hash) {
        return Err("Aleo buy-in transaction block is no longer canonical".into());
    }
    let transaction = block
        .get("transactions")
        .and_then(serde_json::Value::as_array)
        .and_then(|transactions| {
            transactions.iter().find(|confirmed| {
                confirmed
                    .pointer("/transaction/id")
                    .and_then(serde_json::Value::as_str)
                    == Some(transaction_id)
            })
        });
    let Some(confirmed) = transaction else {
        if block
            .get("aborted_transaction_ids")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id.as_str() == Some(transaction_id)))
        {
            return Ok(PublicCreditTransferObservation::Rejected);
        }
        return Err("Aleo buy-in block does not contain the submitted transaction".into());
    };
    match confirmed.get("status").and_then(serde_json::Value::as_str) {
        Some("rejected") => return Ok(PublicCreditTransferObservation::Rejected),
        Some("accepted") => {}
        Some(status) => return Err(format!("unknown Aleo buy-in transaction status {status}")),
        None => return Err("Aleo buy-in transaction status is missing".into()),
    }
    let transaction = confirmed
        .get("transaction")
        .ok_or("accepted Aleo buy-in transaction is missing its body")?;
    if public_fee_payer(transaction).as_deref() != Some(sender) {
        return Err("Aleo buy-in transaction was not paid by the authenticated wallet".into());
    }
    let amount_literal = format!("{microcredits}u64");
    let has_exact_transfer = transaction
        .pointer("/execution/transitions")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|transitions| {
            transitions.iter().any(|transition| {
                transition.get("program").and_then(serde_json::Value::as_str)
                    == Some("credits.aleo")
                    && transition.get("function").and_then(serde_json::Value::as_str)
                        == Some("transfer_public")
                    && transition
                        .get("inputs")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|inputs| {
                            inputs.len() == 2
                                && inputs[0].get("type").and_then(serde_json::Value::as_str)
                                    == Some("public")
                                && inputs[0].get("value").and_then(serde_json::Value::as_str)
                                    == Some(recipient)
                                && inputs[1].get("type").and_then(serde_json::Value::as_str)
                                    == Some("public")
                                && inputs[1].get("value").and_then(serde_json::Value::as_str)
                                    == Some(amount_literal.as_str())
                        })
            })
        });
    if !has_exact_transfer {
        return Err("Aleo buy-in transaction does not contain the required public-credit transfer".into());
    }
    Ok(PublicCreditTransferObservation::Accepted { block_height: height })
}

fn public_fee_payer(transaction: &serde_json::Value) -> Option<String> {
    let fee = transaction.pointer("/fee/transition")?;
    if fee.get("program")?.as_str()? != "credits.aleo"
        || fee.get("function")?.as_str()? != "fee_public"
    {
        return None;
    }
    fee.get("outputs")?
        .as_array()?
        .iter()
        .filter_map(|output| output.get("value")?.as_str())
        .flat_map(|value| value.split(|character: char| !character.is_ascii_alphanumeric()))
        .find(|token| token.starts_with("aleo1") && token.len() > 20)
        .map(str::to_owned)
}

async fn observe_table_creation(
    state: &AppState,
    transaction_id: &str,
    table_id: [u8; 32],
) -> Result<Option<aleo_finality::AleoFinalityObservation>, ApiError> {
    let network = state.network;
    let rpc_url = state.rpc_url.clone();
    let inclusion_observer_rpc_url = state.inclusion_observer_rpc_url.clone();
    let confirmations = state.minimum_confirmations;
    let transaction_id = transaction_id.to_owned();
    tokio::task::spawn_blocking(move || match network {
        AleoNetwork::Testnet => ExplorerAleoRpc::<TestnetV0>::new_with_inclusion_observer(
            &rpc_url,
            inclusion_observer_rpc_url.as_deref(),
            "testnet",
            confirmations,
        )
        .and_then(|rpc| {
            rpc.observe_program_transition(
                &transaction_id,
                table_id,
                aleo_runtime::ALEO_STATE_PROGRAM,
                "create_table_v1",
            )
        }),
        AleoNetwork::Mainnet => ExplorerAleoRpc::<MainnetV0>::new_with_inclusion_observer(
            &rpc_url,
            inclusion_observer_rpc_url.as_deref(),
            "mainnet",
            confirmations,
        )
        .and_then(|rpc| {
            rpc.observe_program_transition(
                &transaction_id,
                table_id,
                aleo_runtime::ALEO_STATE_PROGRAM,
                "create_table_v1",
            )
        }),
        AleoNetwork::Mock => Err(aleo_runtime::RuntimeError::InvalidRequest(
            "mock tables have no Aleo creation transaction".into(),
        )),
    })
    .await
    .map_err(|error| ApiError::unavailable(format!("Aleo observation task failed: {error}")))?
    .map_err(|error| ApiError::unavailable(error.to_string()))
}

#[cfg(test)]
fn local_initial_table(
    network: AleoNetwork,
    players: &[String],
    nonce: u64,
) -> Result<BettingTableState, ApiError> {
    local_initial_table_with_deck_and_timeouts(
        network,
        players,
        nonce,
        std::array::from_fn(|index| index as u8),
        DEFAULT_BETTING_TIMEOUT_BLOCKS,
        DEFAULT_REVEAL_TIMEOUT_BLOCKS,
    )
}

#[cfg(test)]
fn local_initial_table_with_deck_and_timeouts(
    network: AleoNetwork,
    players: &[String],
    nonce: u64,
    deck: [u8; aleo_varuna::DECK_SIZE],
    betting_timeout_blocks: u32,
    reveal_timeout_blocks: u32,
) -> Result<BettingTableState, ApiError> {
    local_initial_table_with_deck_and_timeouts_and_buy_in(
        network,
        players,
        nonce,
        deck,
        betting_timeout_blocks,
        reveal_timeout_blocks,
        server_holdem::DEFAULT_BUY_IN,
    )
}

fn local_initial_table_with_deck_and_timeouts_and_buy_in(
    network: AleoNetwork,
    players: &[String],
    nonce: u64,
    deck: [u8; aleo_varuna::DECK_SIZE],
    betting_timeout_blocks: u32,
    reveal_timeout_blocks: u32,
    buy_in: u64,
) -> Result<BettingTableState, ApiError> {
    server_holdem::validate_buy_in(buy_in).map_err(ApiError::bad_request)?;
    let table_seed = 50_000u64.saturating_add(nonce);
    let table = if network == AleoNetwork::Mock {
        NativeField::from_u64(table_seed)
    } else {
        let random = (u128::from(OsRng.next_u64()) << 64) | u128::from(OsRng.next_u64());
        NativeField::from_u128(random.max(1))
    };
    let table_value = nonzero_hash_u64(&[
        b"zgame-aleo/table-seed-v1",
        &field_digest(table)?,
        &table_seed.to_le_bytes(),
    ]);
    let lineage = NativeField::from_u64(table_value.saturating_add(9));
    let participant_mask = 0b111;
    let opening = deck_opening_root_native(table, 1, participant_mask, lineage, &deck)
        .map_err(|error| ApiError::internal(format!("deck opening: {error}")))?;
    let rules = BettingRules {
        table_id: table,
        max_players: 3,
        small_blind: 5,
        big_blind: 10,
        betting_timeout_blocks,
        reveal_timeout_blocks,
        rit_mode: 0,
        other_rules_root: NativeField::from_u64(table_value.saturating_add(1)),
    };
    let mut seats = [empty_seat(); MAX_SEATS];
    for (index, address) in players.iter().enumerate() {
        let (stack, bet) = match index {
            0 => (
                buy_in.saturating_sub(server_holdem::SMALL_BLIND),
                server_holdem::SMALL_BLIND,
            ),
            1 => (
                buy_in.saturating_sub(server_holdem::BIG_BLIND),
                server_holdem::BIG_BLIND,
            ),
            _ => (buy_in, 0),
        };
        seats[index] = SeatOpening {
            address_commitment: player_address_field(network, address)?,
            key_commitment: NativeField::from_u64(nonzero_hash_u64(&[
                b"zgame-aleo/seat-key-v1",
                address.as_bytes(),
            ])),
            stack,
            bet,
            total_bet: bet,
            pending_addon: 0,
            status: 2,
            folded: false,
            all_in: false,
            occupied: true,
        };
    }
    let global = BettingGlobal {
        table_id: table,
        rules_root: hash_rules_native(&rules)
            .map_err(|error| ApiError::internal(format!("rules root: {error}")))?,
        hand_id: 1,
        call_seq: 0,
        street: 2,
        current_turn: 2,
        seat_capacity: 3,
        button: 2,
        acted_mask: 0,
        occupied_mask: participant_mask,
        live_mask: participant_mask,
        active_mask: participant_mask,
        matched_mask: 0b010,
        dealt_mask: participant_mask,
        deck_contributor_mask: participant_mask,
        current_bet: 10,
        min_raise: 10,
        // Current-street blind postings remain in `bets`; the canonical
        // Aleo state moves them into `pot` when the street closes.
        pot: 0,
        chip_pool: buy_in
            .checked_mul(server_holdem::SEATS as u64)
            .ok_or_else(|| ApiError::bad_request("buy-in chip pool overflows"))?,
        reveal_phase: 0,
        community_cards_count: 0,
        cards_dealt: 6,
        runout_count: 1,
        shared_prefix_len: 0,
        second_board_cards_count: 0,
        other_global_root: NativeField::from_u64(table_value.saturating_add(2)),
    };
    let state = BettingTableState {
        rules,
        global,
        seats,
        bets: [5, 10, 0, 0, 0, 0, 0, 0, 0],
        lifecycle: BettingLifecycle {
            table_id: table,
            hand_id: 1,
            call_seq: 0,
            street: 2,
            current_turn: 2,
            deadline_subject: 2,
            timeout_blocks: betting_timeout_blocks,
            time_bank_root: NativeField::from_u64(table_value.saturating_add(3)),
        },
        fee_config: FeeConfig {
            rake_bps: 0,
            rake_cap: 100,
            operator_share_bps: 0,
            operator_recipient: NativeField::from_u64(table_value.saturating_add(4)),
            protocol_recipient: NativeField::from_u64(table_value.saturating_add(5)),
        },
        overlay: RoundOverlayState {
            opening_root: opening,
            economic_state_root: NativeField::from_u64(table_value.saturating_add(8)),
            table_id: table,
            hand_id: 1,
            action_index: 1,
            phase: 1,
            participant_mask,
            shuffle_mask: participant_mask,
            deck_lineage_root: lineage,
            reveal_schedule_root: round_deal_schedule_root_native(
                table,
                1,
                participant_mask,
                opening,
                lineage,
            )
            .map_err(|error| ApiError::internal(format!("deal schedule: {error}")))?,
        },
        transition_commitment: NativeField::from_u64(table_value.saturating_add(7)),
    };
    state
        .validate()
        .map_err(|error| ApiError::internal(format!("initial table: {error}")))?;
    Ok(state)
}

fn shuffled_deck() -> [u8; aleo_varuna::DECK_SIZE] {
    let mut deck = std::array::from_fn(|index| index as u8);
    deck.shuffle(&mut OsRng);
    deck
}

fn empty_seat() -> SeatOpening {
    SeatOpening {
        address_commitment: NativeField::from_u64(0),
        key_commitment: NativeField::from_u64(0),
        stack: 0,
        bet: 0,
        total_bet: 0,
        pending_addon: 0,
        status: 0,
        folded: false,
        all_in: false,
        occupied: false,
    }
}

fn canonical_player(network: AleoNetwork, address: &str) -> Result<String, ApiError> {
    match network {
        AleoNetwork::Mock => {
            let name = address.strip_prefix("mock:").unwrap_or_default();
            if name.is_empty()
                || name.len() > 64
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                return Err(ApiError::bad_request("invalid mock Aleo player address"));
            }
            Ok(format!("mock:{name}"))
        }
        AleoNetwork::Testnet => Address::<TestnetV0>::from_str(address)
            .map(|value| value.to_string())
            .map_err(|_| ApiError::bad_request("invalid Testnet Aleo player address")),
        AleoNetwork::Mainnet => Address::<MainnetV0>::from_str(address)
            .map(|value| value.to_string())
            .map_err(|_| ApiError::bad_request("invalid Mainnet Aleo player address")),
    }
}

fn executor_address(network: AleoNetwork, private_key: &str) -> Result<String, ServerError> {
    match network {
        AleoNetwork::Testnet => {
            let key = PrivateKey::<TestnetV0>::from_str(private_key.trim())
                .map_err(|error| ServerError::ProvingConfig(error.to_string()))?;
            Address::try_from(&key)
                .map(|address| address.to_string())
                .map_err(|error| ServerError::ProvingConfig(error.to_string()))
        }
        AleoNetwork::Mainnet => {
            let key = PrivateKey::<MainnetV0>::from_str(private_key.trim())
                .map_err(|error| ServerError::ProvingConfig(error.to_string()))?;
            Address::try_from(&key)
                .map(|address| address.to_string())
                .map_err(|error| ServerError::ProvingConfig(error.to_string()))
        }
        AleoNetwork::Mock => Err(ServerError::ProvingConfig(
            "mock mode cannot configure an Aleo executor key".into(),
        )),
    }
}

fn player_address_field(network: AleoNetwork, address: &str) -> Result<NativeField, ApiError> {
    match network {
        AleoNetwork::Mock => Ok(NativeField::from_u64(nonzero_hash_u64(&[
            b"zgame-aleo/mock-address-field-v1",
            address.as_bytes(),
        ]))),
        AleoNetwork::Testnet => {
            let field = Address::<TestnetV0>::from_str(address)
                .map_err(|_| ApiError::bad_request("invalid Testnet Aleo address"))?
                .to_field()
                .map_err(|error| ApiError::internal(error.to_string()))?;
            let bytes = field
                .to_bytes_le()
                .map_err(|error| ApiError::internal(error.to_string()))?;
            NativeField::from_bytes_le(&bytes)
                .map_err(|error| ApiError::internal(error.to_string()))
        }
        AleoNetwork::Mainnet => Address::<MainnetV0>::from_str(address)
            .map_err(|_| ApiError::bad_request("invalid Mainnet Aleo address"))?
            .to_field()
            .map_err(|error| ApiError::internal(error.to_string())),
    }
}

fn field_digest(field: NativeField) -> Result<[u8; 32], ApiError> {
    field
        .to_bytes_le()
        .map_err(|error| ApiError::internal(error.to_string()))?
        .try_into()
        .map_err(|_| ApiError::internal("Aleo field encoding is not 32 bytes"))
}

fn field_hex(field: NativeField) -> Result<String, ApiError> {
    Ok(hex::encode(field_digest(field)?))
}

/// The coordinator persists table IDs as exact 32-byte little-endian hex,
/// while Aleo Explorer presents the same value as a `field` literal. HTTP
/// clients may use either representation.
fn canonical_table_id(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(value.to_ascii_lowercase());
    }
    if value.ends_with("field") {
        let field = NativeField::from_str(value).map_err(|_| {
            ApiError::bad_request("table_id must be 32-byte hex or a canonical Aleo field")
        })?;
        return field_hex(field);
    }
    Err(ApiError::bad_request(
        "table_id must be 32-byte hex or a canonical Aleo field",
    ))
}

fn opaque_digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    hash.finalize().into()
}

fn opaque_id(parts: &[&[u8]]) -> String {
    hex::encode(opaque_digest(parts))
}

fn nonzero_hash_u64(parts: &[&[u8]]) -> u64 {
    let digest = opaque_digest(parts);
    u64::from_le_bytes(digest[..8].try_into().expect("fixed SHA-256 prefix")) | 1
}

fn mock_action_signature(address: &str, message: &[u8]) -> String {
    format!(
        "mock-action-signature:{}",
        opaque_id(&[
            b"zgame-aleo/mock-action-signature-v1",
            address.as_bytes(),
            message,
        ])
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request,
    };
    use snarkvm_utilities::TestRng;
    use tower::ServiceExt;

    fn config() -> ServerConfig {
        ServerConfig {
            bind_addr: "127.0.0.1:0".parse().unwrap(),
            network: AleoNetwork::Mock,
            audience: "http://localhost:5173".into(),
            allowed_origin: "http://localhost:5173".into(),
            session_secret: vec![7; 32],
            rpc_url: "https://api.explorer.provable.com/v1".into(),
            inclusion_observer_rpc_url: None,
            minimum_confirmations: 2,
            betting_timeout_blocks: DEFAULT_BETTING_TIMEOUT_BLOCKS,
            reveal_timeout_blocks: DEFAULT_REVEAL_TIMEOUT_BLOCKS,
            server_turn_timeout_seconds: 20,
            gameplay_mode: GameplayMode::Server,
            proving: None,
            settlement_execution: None,
            settlement_program: "zgame_poker_settlement_v1.aleo".into(),
        }
    }

    fn test_root(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "zgame-aleo-server-{label}-{}-{}",
            std::process::id(),
            unix_seconds()
        ))
    }

    async fn mock_session_token(app: &Router) -> String {
        mock_session_token_for(app, "mock:status").await
    }

    async fn mock_session_token_for(app: &Router, address: &str) -> String {
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/auth/challenge")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({ "address": address }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        let challenge: ChallengeResponse =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/auth/session")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&SessionRequest {
                            address: challenge.address,
                            nonce: challenge.nonce.clone(),
                            signature: format!("mock-signature:{}", challenge.nonce),
                        })
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        serde_json::from_slice::<SessionResponse>(
            &to_bytes(response.into_body(), usize::MAX).await.unwrap(),
        )
        .unwrap()
        .token
    }

    async fn submit_mock_action(
        app: &Router,
        token: &str,
        table_id: &str,
        _address: &str,
        kind: &str,
    ) -> serde_json::Value {
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/server"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(serde_json::json!({ "kind": kind }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        serde_json::from_slice(&body).unwrap()
    }

    #[tokio::test]
    async fn cors_allows_each_configured_browser_origin() {
        let mut server_config = config();
        server_config.allowed_origin =
            "https://secretpokers.com, https://www.secretpokers.com".into();
        let app = router(&server_config).unwrap();

        for origin in ["https://secretpokers.com", "https://www.secretpokers.com"] {
            let response = app
                .clone()
                .oneshot(
                    Request::options("/api/aleo/auth/challenge")
                        .header(header::ORIGIN, origin)
                        .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                        .header(header::ACCESS_CONTROL_REQUEST_HEADERS, "content-type")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(
                response.headers()[header::ACCESS_CONTROL_ALLOW_ORIGIN],
                origin
            );
        }
    }

    #[tokio::test]
    async fn mock_browser_wallet_completes_http_challenge_session_flow() {
        let app = router(&config()).unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/auth/challenge")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"address":"mock:alice"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let challenge: ChallengeResponse =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/auth/session")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::to_vec(&SessionRequest {
                            address: challenge.address,
                            nonce: challenge.nonce.clone(),
                            signature: format!("mock-signature:{}", challenge.nonce),
                        })
                        .unwrap(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let session: SessionResponse =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::get("/api/aleo/auth/me")
                    .header(header::AUTHORIZATION, format!("Bearer {}", session.token))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn relation_catalog_is_served_by_zgame_aleo_itself() {
        let response = router(&config())
            .unwrap()
            .oneshot(
                Request::get("/api/aleo/relations")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let relations: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let relations = relations.as_array().unwrap();
        assert_eq!(relations.len(), PRODUCT_RELATIONS.len());
        assert!(relations.iter().any(|relation| {
            relation["relation"] == "CallRoundAdvance"
                && relation["parent_public_inputs"] == 26
                && relation["overlay_public_inputs"] == 19
                && relation["leo_function"] == "apply_call_round_advance_v1"
        }));
    }

    #[tokio::test]
    async fn proving_status_is_explicitly_disabled_without_a_deployment() {
        let app = router(&config()).unwrap();
        let token = mock_session_token(&app).await;
        let response = app
            .oneshot(
                Request::get("/api/aleo/proving")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let status: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(status["enabled"], false);
        assert_eq!(status["workers"], serde_json::json!([]));
    }

    #[test]
    fn aleo_native_game_store_survives_restart_without_a_legacy_schema() {
        let root = test_root("durable-game");
        let path = root.join("game").join("game.borsh");
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let betting = local_initial_table(AleoNetwork::Mock, &players, 7).unwrap();
        let id = field_hex(betting.global.table_id).unwrap();
        let expected_head = betting.logical_head().unwrap();
        let mut store = GameStore::open(Some(path.clone())).unwrap();
        store.nonce = 41;
        store.tables.insert(
            id.clone(),
            TableRecord {
                id: id.clone(),
                lobby_slot: None,
                players: players.clone(),
                buy_in: server_holdem::DEFAULT_BUY_IN,
                buy_in_intents: Vec::new(),
                funding_transactions: Vec::new(),
                phase: TablePhase::Betting(betting),
                deck: std::array::from_fn(|index| index as u8),
                last_job: Some("durable-job".into()),
                settlement: None,
                settlement_history: Vec::new(),
                pending_leave_mask: 0,
                leaves: Vec::new(),
                turn_started_at: unix_seconds(),
                chain: TableChainState::Mock,
            },
        );
        store.persist().unwrap();
        drop(store);

        let reopened = GameStore::open(Some(path)).unwrap();
        assert_eq!(reopened.nonce, 41);
        let table = reopened.tables.get(&id).unwrap();
        assert_eq!(table.players, players);
        assert_eq!(table.last_job.as_deref(), Some("durable-job"));
        let TablePhase::Betting(state) = &table.phase else {
            panic!("betting phase changed across restart")
        };
        assert_eq!(state.logical_head().unwrap(), expected_head);
        assert!(matches!(table.chain, TableChainState::Mock));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn server_snapshot_writer_merges_concurrent_table_updates() {
        let root = test_root("server-snapshot-writer");
        let path = root.join("game").join("game.borsh");
        let loaded = GameStore::open_with_sync(Some(path.clone()), false).unwrap();
        let writer = AsyncSnapshotWriter::start(path.clone(), loaded.snapshot_payload());
        let server = ServerGameStore::from_game(loaded, Some(Arc::clone(&writer)));
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];

        for nonce in [101, 202] {
            let betting = local_initial_table(AleoNetwork::Mock, &players, nonce).unwrap();
            let id = field_hex(betting.global.table_id).unwrap();
            server
                .insert_table(TableRecord {
                    id: id.clone(),
                    lobby_slot: None,
                    players: players.clone(),
                    buy_in: server_holdem::DEFAULT_BUY_IN,
                    buy_in_intents: Vec::new(),
                    funding_transactions: Vec::new(),
                    phase: TablePhase::Betting(betting),
                    deck: std::array::from_fn(|index| index as u8),
                    last_job: Some(format!("job-{nonce}")),
                    settlement: None,
                    settlement_history: Vec::new(),
                    pending_leave_mask: 0,
                    leaves: Vec::new(),
                    turn_started_at: unix_seconds(),
                    chain: TableChainState::Mock,
                })
                .unwrap();
            server.persist_table(&id).unwrap();
        }

        let mut restored = None;
        for _ in 0..100 {
            if let Ok(store) = GameStore::open_with_sync(Some(path.clone()), false)
                && store.tables.len() == 2
            {
                restored = Some(store);
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let restored = restored.expect("async server snapshot did not converge");
        assert_eq!(restored.tables.len(), 2);
        assert!(restored.tables.values().all(|table| {
            table
                .last_job
                .as_deref()
                .is_some_and(|job| job.starts_with("job-"))
        }));
        drop(server);
        drop(writer);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn testnet_table_creation_uses_the_canonical_aleo_genesis_call() {
        let rng = &mut TestRng::default();
        let players = (0..3)
            .map(|_| {
                let key = PrivateKey::<TestnetV0>::new(rng).unwrap();
                Address::try_from(&key).unwrap().to_string()
            })
            .collect::<Vec<_>>();
        let state = local_initial_table(AleoNetwork::Testnet, &players, 11).unwrap();
        assert_eq!(
            state.rules.betting_timeout_blocks,
            DEFAULT_BETTING_TIMEOUT_BLOCKS
        );
        assert_eq!(
            state.rules.reveal_timeout_blocks,
            DEFAULT_REVEAL_TIMEOUT_BLOCKS
        );
        let operator = &players[0];
        let (expected, call) = table_creation_call(&state, operator, 12).unwrap();
        assert_eq!(call.program, aleo_runtime::ALEO_STATE_PROGRAM);
        assert_eq!(call.function, "create_table_v1");
        assert_eq!(call.inputs.len(), 1);
        assert!(call.inputs[0].contains(&format!(
            "timeout_blocks: {}u32",
            DEFAULT_BETTING_TIMEOUT_BLOCKS
        )));
        assert!(call.inputs[0].contains(&format!("table_id: {}", state.global.table_id)));
        assert!(call.inputs[0].contains(&format!("operator: {operator}")));
        assert_eq!(expected.logical, state.logical_head().unwrap());

        let table = TableRecord {
            id: field_hex(state.global.table_id).unwrap(),
            lobby_slot: None,
            players,
            buy_in: server_holdem::DEFAULT_BUY_IN,
            buy_in_intents: Vec::new(),
            funding_transactions: Vec::new(),
            phase: TablePhase::Betting(state),
            deck: std::array::from_fn(|index| index as u8),
            last_job: None,
            settlement: None,
            settlement_history: Vec::new(),
            pending_leave_mask: 0,
            leaves: Vec::new(),
            turn_started_at: unix_seconds(),
            chain: TableChainState::Prepared {
                expected,
                call: call.clone(),
            },
        };
        let response = table_response(&table).unwrap();
        assert_eq!(response.chain_status, "prepared");
        assert!(response.available_actions.is_empty());
        assert_eq!(response.creation_call.unwrap().function, "create_table_v1");
    }

    #[test]
    fn custom_buy_in_is_committed_in_the_aleo_genesis_state() {
        let players = vec![
            "mock:alice".to_owned(),
            "mock:bob".to_owned(),
            "mock:carol".to_owned(),
        ];
        let state = local_initial_table_with_deck_and_timeouts_and_buy_in(
            AleoNetwork::Mock,
            &players,
            17,
            std::array::from_fn(|index| index as u8),
            DEFAULT_BETTING_TIMEOUT_BLOCKS,
            DEFAULT_REVEAL_TIMEOUT_BLOCKS,
            250,
        )
        .unwrap();
        assert_eq!(state.global.chip_pool, 750);
        assert_eq!(state.seats[0].stack, 245);
        assert_eq!(state.seats[0].bet, 5);
        assert_eq!(state.seats[1].stack, 240);
        assert_eq!(state.seats[1].bet, 10);
        assert_eq!(state.seats[2].stack, 250);
    }

    #[test]
    fn server_table_snapshots_reveal_only_the_authenticated_players_cards() {
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let deck = std::array::from_fn(|index| index as u8);
        let initial = server_holdem::ServerHoldemState::new(
            deck,
            [server_holdem::DEFAULT_BUY_IN; server_holdem::SEATS],
            1,
            0,
        )
        .unwrap();
        let alice_cards = initial.hole_cards[0];
        let called = initial
            .apply(server_holdem::ServerAction::Call)
            .unwrap()
            .state;
        let called = called
            .apply(server_holdem::ServerAction::Call)
            .unwrap()
            .state;
        let flop = called
            .apply(server_holdem::ServerAction::Check)
            .unwrap()
            .state;
        let table = TableRecord {
            id: "private-cards-table".into(),
            lobby_slot: None,
            players,
            buy_in: server_holdem::DEFAULT_BUY_IN,
            buy_in_intents: Vec::new(),
            funding_transactions: Vec::new(),
            phase: TablePhase::Server(flop),
            deck,
            last_job: None,
            settlement: None,
            settlement_history: Vec::new(),
            pending_leave_mask: 0,
            leaves: Vec::new(),
            turn_started_at: unix_seconds(),
            chain: TableChainState::Mock,
        };

        let public = table_response(&table).unwrap();
        assert_eq!(public.community.len(), 3);
        assert_eq!(public.hole_cards, None);
        assert_eq!(
            table_response_for(&table, Some("mock:alice"))
                .unwrap()
                .hole_cards,
            Some(alice_cards)
        );
        assert_eq!(
            table_response_for(&table, Some("mock:spectator"))
                .unwrap()
                .hole_cards,
            None
        );
    }

    #[test]
    fn explorer_field_table_id_maps_to_the_coordinator_key() {
        assert_eq!(
            canonical_table_id("145045478427176172933208819094996480851field").unwrap(),
            "53738916ba9a797f3f8c7e9036be1e6d00000000000000000000000000000000"
        );
    }

    #[tokio::test]
    async fn server_gameplay_does_not_create_action_proofs() {
        let app = router(&config()).unwrap();
        let token = mock_session_token_for(&app, "mock:alice").await;
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        let table: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let table_id = table["id"].as_str().unwrap();
        assert_eq!(table["current_turn"], "mock:alice");
        assert!(
            table["available_actions"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("call"))
        );

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/preview"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"kind":"call"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(
            error["error"]
                .as_str()
                .unwrap()
                .contains("does not create action previews")
        );

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/server"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"kind":"call"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let submitted: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(submitted["status"], "finalized");
        assert_eq!(submitted["table"]["call_seq"], 1);
        assert_eq!(submitted["table"]["current_turn"], "mock:bob");
        assert!(submitted["table"]["last_job"].is_null());
        let action_receipt = submitted["job_id"].as_str().unwrap();

        let response = app
            .oneshot(
                Request::get(format!("/api/aleo/jobs/{action_receipt}"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let error: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert!(
            error["error"]
                .as_str()
                .unwrap()
                .contains("local receipts, not proof jobs")
        );
    }

    #[tokio::test]
    async fn authenticated_lobby_lists_created_server_tables() {
        let app = router(&config()).unwrap();
        let token = mock_session_token_for(&app, "mock:alice").await;
        let mut created_ids = Vec::new();
        for _ in 0..2 {
            let response = app
                .clone()
                .oneshot(
                    Request::post("/api/aleo/tables")
                        .header(header::AUTHORIZATION, format!("Bearer {token}"))
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(Body::from(r#"{"players":[]}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let table: serde_json::Value =
                serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                    .unwrap();
            created_ids.push(table["id"].as_str().unwrap().to_owned());
        }

        let response = app
            .oneshot(
                Request::get("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let tables: Vec<serde_json::Value> =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(tables.len(), 2);
        assert!(tables.iter().all(|table| {
            table["phase"] == "betting"
                && table["chain_status"] == "mock"
                && table["seats"]
                    .as_array()
                    .is_some_and(|seats| seats.len() == 3)
        }));
        assert!(
            created_ids
                .iter()
                .all(|id| tables.iter().any(|table| table["id"] == *id))
        );
    }

    #[tokio::test]
    async fn fixed_lobby_slot_rejects_duplicates_and_ignores_legacy_tables() {
        let app = router(&config()).unwrap();
        let token = mock_session_token_for(&app, "mock:alice").await;
        let legacy = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(legacy.status(), StatusCode::OK);

        let slotted = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[],"lobby_slot":3}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(slotted.status(), StatusCode::OK);
        let slotted_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(slotted.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(slotted_body["lobby_slot"], 3);

        let duplicate = app
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[],"lobby_slot":3}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(duplicate.status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn server_action_fast_path_advances_without_a_wallet_signature() {
        let app = router(&config()).unwrap();
        let token = mock_session_token_for(&app, "mock:alice").await;
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let table: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let table_id = table["id"].as_str().unwrap();
        assert_eq!(table["current_turn"], "mock:alice");
        let response = app
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/server"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"kind":"call"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let result: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(result["status"], "finalized");
        assert_eq!(result["table"]["current_turn"], "mock:bob");
        assert_eq!(result["table"]["call_seq"], 1);
    }

    #[tokio::test]
    async fn sustained_server_actions_stay_local_and_do_not_create_proof_jobs() {
        let app = router(&config()).unwrap();
        let tokens = HashMap::from([
            (
                "mock:alice",
                mock_session_token_for(&app, "mock:alice").await,
            ),
            ("mock:bob", mock_session_token_for(&app, "mock:bob").await),
            (
                "mock:carol",
                mock_session_token_for(&app, "mock:carol").await,
            ),
        ]);
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", tokens["mock:alice"]),
                    )
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let created: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let table_id = created["id"].as_str().unwrap().to_owned();
        let mut actor = created["current_turn"].as_str().unwrap().to_owned();
        let mut action_receipt = String::new();

        // Folding is intentionally cheap but still exercises authentication,
        // table locking and persistence scheduling. A completed hand now has
        // a real admission intermission, so one action is enough to verify
        // that no Varuna job or Aleo RPC request is created.
        for _ in 0..1 {
            let result =
                submit_mock_action(&app, &tokens[actor.as_str()], &table_id, &actor, "fold").await;
            assert_eq!(result["status"], "finalized");
            action_receipt = result["job_id"].as_str().unwrap().to_owned();
            actor = result["table"]["current_turn"].as_str().unwrap().to_owned();
        }

        let response = app
            .oneshot(
                Request::get(format!("/api/aleo/jobs/{action_receipt}"))
                    .header(
                        header::AUTHORIZATION,
                        format!("Bearer {}", tokens["mock:alice"]),
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn create_table_uses_validated_buy_in_for_each_server_stack() {
        let app = router(&config()).unwrap();
        let token = mock_session_token_for(&app, "mock:alice").await;
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[],"buy_in":250}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let table: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let stacks = table["seats"]
            .as_array()
            .unwrap()
            .iter()
            .map(|seat| seat["stack"].as_u64().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(stacks, vec![250, 245, 240]);

        let response = app
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[],"buy_in":5}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn testnet_server_action_never_touches_rpc_or_proof_runtime() {
        let mut server_config = config();
        server_config.network = AleoNetwork::Testnet;
        server_config.rpc_url = "http://127.0.0.1:1".into();
        let state = AppState::new(&server_config).unwrap();
        assert!(state.proving.is_none());
        let server = state.server_game.clone().unwrap();

        let rng = &mut TestRng::default();
        let players = (0..3)
            .map(|_| {
                let key = PrivateKey::<TestnetV0>::new(rng).unwrap();
                Address::try_from(&key).unwrap().to_string()
            })
            .collect::<Vec<_>>();
        let betting = local_initial_table(AleoNetwork::Testnet, &players, 31).unwrap();
        let actor = players[usize::from(betting.global.current_turn)].clone();
        let table_id = field_hex(betting.global.table_id).unwrap();
        server
            .insert_table(TableRecord {
                id: table_id.clone(),
                lobby_slot: None,
                players: players.clone(),
                buy_in: server_holdem::DEFAULT_BUY_IN,
                buy_in_intents: Vec::new(),
                funding_transactions: Vec::new(),
                phase: TablePhase::Betting(betting),
                deck: std::array::from_fn(|index| index as u8),
                last_job: None,
                settlement: None,
                settlement_history: Vec::new(),
                pending_leave_mask: 0,
                leaves: Vec::new(),
                turn_started_at: unix_seconds(),
                // The genesis transaction is treated as already bought in;
                // this action must not attempt to observe it again.
                chain: TableChainState::Confirmed {
                    transaction_id: "at1testnet-genesis".into(),
                    block_height: 1,
                },
            })
            .unwrap();

        let claims = SessionClaims {
            version: 1,
            address: actor,
            audience: server_config.audience,
            expires_at: unix_seconds().saturating_add(300),
        };
        let result = server_action_per_table(
            &state,
            server,
            table_id,
            claims,
            ActionRequest {
                kind: "call".into(),
                amount: None,
            },
            server_holdem::ServerAction::Call,
        )
        .await
        .unwrap()
        .0;
        assert_eq!(result.status, "finalized");
        assert_eq!(result.table.call_seq, 1);
    }

    #[test]
    fn server_timeout_watchdog_folds_an_expired_turn_without_a_browser_request() {
        let state = AppState::new(&config()).unwrap();
        let server = state.server_game.clone().unwrap();
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let table_id = "timeout-watchdog-table".to_owned();
        let hold_em = server_holdem::ServerHoldemState::new(
            std::array::from_fn(|index| index as u8),
            [server_holdem::DEFAULT_BUY_IN; server_holdem::SEATS],
            1,
            0,
        )
        .unwrap();
        assert_eq!(hold_em.current_turn, 0);
        server
            .insert_table(TableRecord {
                id: table_id.clone(),
                lobby_slot: None,
                players,
                buy_in: server_holdem::DEFAULT_BUY_IN,
                buy_in_intents: Vec::new(),
                funding_transactions: Vec::new(),
                phase: TablePhase::Server(hold_em),
                deck: std::array::from_fn(|index| index as u8),
                last_job: None,
                settlement: None,
                settlement_history: Vec::new(),
                pending_leave_mask: 0,
                leaves: Vec::new(),
                turn_started_at: 100,
                chain: TableChainState::Mock,
            })
            .unwrap();

        assert_eq!(advance_expired_server_tables_once(&state, 119).unwrap(), 0);
        assert_eq!(advance_expired_server_tables_once(&state, 120).unwrap(), 1);
        let table = server.table(&table_id).unwrap();
        let table = table.lock().unwrap();
        let TablePhase::Server(advanced) = &table.phase else {
            panic!("watchdog must retain server Hold'em state")
        };
        assert!(advanced.seats[0].folded);
        assert_eq!(advanced.current_turn, 1);
        assert_eq!(table.turn_started_at, 120);
    }

    #[test]
    fn completed_hand_holds_next_hand_until_intermission_deadline() {
        let now = unix_seconds();
        let deadline = now.saturating_add(SERVER_HAND_INTERMISSION_SECONDS);
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let mut table = TableRecord {
            id: "intermission-table".into(),
            lobby_slot: Some(1),
            players,
            buy_in: server_holdem::DEFAULT_BUY_IN,
            buy_in_intents: Vec::new(),
            funding_transactions: Vec::new(),
            phase: TablePhase::Server(
                server_holdem::ServerHoldemState::new(
                    std::array::from_fn(|index| index as u8),
                    [server_holdem::DEFAULT_BUY_IN; server_holdem::SEATS],
                    2,
                    0,
                )
                .unwrap(),
            ),
            deck: std::array::from_fn(|index| index as u8),
            last_job: None,
            settlement: Some(SettlementRecord {
                hand_id: 1,
                winner_mask: 1,
                gross_pot: 300,
                payouts: [300, 0, 0, 0, 0, 0, 0, 0, 0],
                status: SettlementStatus::Confirmed,
                transaction_id: Some("mock-settlement".into()),
                error: None,
            }),
            settlement_history: Vec::new(),
            pending_leave_mask: 0,
            leaves: Vec::new(),
            turn_started_at: deadline,
            chain: TableChainState::Mock,
        };
        let view = table_response(&table).unwrap();
        assert_eq!(view.hand_id, 2);
        assert_eq!(view.next_hand_at, Some(deadline));
        let request = ActionRequest {
            kind: "check".into(),
            amount: None,
        };
        assert!(
            apply_server_action_to_table(
                &mut table,
                "intermission-table",
                "mock:alice",
                Some("mock:alice"),
                server_holdem::ServerAction::Check,
                &request,
                0,
                now.saturating_add(1),
            )
            .is_err()
        );

        let state = AppState::new(&config()).unwrap();
        let server = state.server_game.clone().unwrap();
        server.insert_table(table).unwrap();
        assert_eq!(
            advance_expired_server_tables_once(&state, deadline).unwrap(),
            1
        );
        let table = server.table("intermission-table").unwrap();
        let table = table.lock().unwrap();
        assert!(table.settlement.is_none());
        assert!(table_response(&table).unwrap().next_hand_at.is_none());
    }

    #[tokio::test]
    async fn consecutive_folds_settle_and_start_the_next_aleo_native_hand() {
        let app = router(&config()).unwrap();
        let alice = mock_session_token_for(&app, "mock:alice").await;
        let bob = mock_session_token_for(&app, "mock:bob").await;
        let response = app
            .clone()
            .oneshot(
                Request::post("/api/aleo/tables")
                    .header(header::AUTHORIZATION, format!("Bearer {alice}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"players":[]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let table: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let table_id = table["id"].as_str().unwrap();

        let first = submit_mock_action(&app, &alice, table_id, "mock:alice", "fold").await;
        assert_eq!(first["table"]["hand_id"], 1);
        assert_eq!(first["table"]["current_turn"], "mock:bob");
        let second = submit_mock_action(&app, &bob, table_id, "mock:bob", "fold").await;
        assert_eq!(second["table"]["hand_id"], 2);
        assert_eq!(second["table"]["call_seq"], 0);
        assert_eq!(second["table"]["phase"], "betting");
        assert_eq!(second["table"]["settlement"]["hand_id"], 1);
        assert_eq!(second["table"]["settlement"]["status"], "pending");
        let settlement = app
            .oneshot(
                Request::get(format!("/api/aleo/tables/{table_id}/settlement"))
                    .header(header::AUTHORIZATION, format!("Bearer {bob}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(settlement.status(), StatusCode::OK);
    }

    #[test]
    fn settled_zero_stack_server_seat_is_released_without_a_leave_proof() {
        let state = server_holdem::ServerHoldemState::new(
            std::array::from_fn(|index| index as u8),
            [0, 100, 100],
            2,
            0,
        )
        .unwrap();
        let mut table = TableRecord {
            id: "zero-stack-seat".into(),
            lobby_slot: Some(1),
            players: vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()],
            buy_in: server_holdem::DEFAULT_BUY_IN,
            buy_in_intents: Vec::new(),
            funding_transactions: Vec::new(),
            phase: TablePhase::Server(state),
            deck: std::array::from_fn(|index| index as u8),
            last_job: None,
            settlement: Some(SettlementRecord {
                hand_id: 1,
                winner_mask: 0b110,
                gross_pot: 300,
                payouts: [0, 150, 150, 0, 0, 0, 0, 0, 0],
                status: SettlementStatus::Pending,
                transaction_id: None,
                error: None,
            }),
            settlement_history: Vec::new(),
            pending_leave_mask: 0,
            leaves: Vec::new(),
            turn_started_at: unix_seconds(),
            chain: TableChainState::Mock,
        };

        assert!(clear_settled_zero_stack_players(&mut table));
        assert_eq!(table.players, vec!["", "mock:bob", "mock:carol"]);
        let response = table_response(&table).unwrap();
        assert_eq!(response.seats[0].address, "");
        assert_eq!(response.seats[0].stack, 0);
    }

    #[test]
    fn local_opening_preserves_chip_conservation_across_round_and_reveal() {
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let state = local_initial_table(AleoNetwork::Mock, &players, 1).unwrap();
        assert_eq!(state.global.pot, 0);
        let PreparedBettingAction::Continue(carol) = state
            .prepare_action(BettingAction::Call, NativeField::from_u64(10_001))
            .unwrap()
        else {
            panic!("button call must stay in the betting relation")
        };
        let PreparedBettingAction::Continue(alice) = carol
            .post_state
            .prepare_action(BettingAction::Call, NativeField::from_u64(10_001))
            .unwrap()
        else {
            panic!("small blind call must stay in the betting relation")
        };
        let PreparedBettingAction::CheckRoundAdvance(bob) = alice
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(10_006))
            .unwrap()
        else {
            panic!("big blind check must close the round")
        };
        let revealed = bob
            .post_state
            .prepare_reveal_complete(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(10_008),
            )
            .unwrap();
        assert_eq!(revealed.post_state.global.street, 3);
        assert_eq!(revealed.post_state.global.pot, 30);

        fn close_checked_round(state: BettingTableState) -> RevealTableState {
            let PreparedBettingAction::Continue(first) = state
                .prepare_action(BettingAction::Check, NativeField::from_u64(10_001))
                .unwrap()
            else {
                panic!("first check must stay in the betting relation")
            };
            let PreparedBettingAction::Continue(second) = first
                .post_state
                .prepare_action(BettingAction::Check, NativeField::from_u64(10_001))
                .unwrap()
            else {
                panic!("second check must stay in the betting relation")
            };
            let PreparedBettingAction::CheckRoundAdvance(closed) = second
                .post_state
                .prepare_action(BettingAction::Check, NativeField::from_u64(10_006))
                .unwrap()
            else {
                panic!("third check must close the round")
            };
            closed.post_state
        }

        let app_state = AppState::new(&config()).unwrap();
        let TablePhase::Betting(turn) = resolve_mock_round(
            &app_state,
            &close_checked_round(revealed.post_state),
            std::array::from_fn(|index| index as u8),
        )
        .unwrap() else {
            panic!("turn reveal must resume betting")
        };
        assert_eq!(turn.global.street, 4);
        let TablePhase::Betting(next_hand) = resolve_mock_round(
            &app_state,
            &close_checked_round(turn),
            std::array::from_fn(|index| index as u8),
        )
        .unwrap() else {
            panic!("showdown and next hand must resume betting")
        };
        assert_eq!(next_hand.global.hand_id, 2);
        assert_eq!(next_hand.global.call_seq, 0);
    }

    #[test]
    fn server_gameplay_advances_rounds_without_a_proving_runtime() {
        let app_state = AppState::new(&config()).unwrap();
        assert!(app_state.proving.is_none());
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let initial = local_initial_table(AleoNetwork::Mock, &players, 21).unwrap();
        let PreparedBettingAction::Continue(first) = initial
            .prepare_action(BettingAction::Call, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("first check must stay in betting")
        };
        let PreparedBettingAction::Continue(second) = first
            .post_state
            .prepare_action(BettingAction::Call, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("second check must stay in betting")
        };
        let PreparedBettingAction::CheckRoundAdvance(closing) = second
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("third check must close the round")
        };
        let phase = post_server_action(
            &app_state,
            &PreparedBettingAction::CheckRoundAdvance(closing),
            std::array::from_fn(|index| index as u8),
        )
        .unwrap()
        .phase;
        let TablePhase::Betting(next_street) = phase else {
            panic!("server transition must return to betting")
        };
        assert_eq!(next_street.global.street, 3);
    }

    #[test]
    fn server_gameplay_runs_all_streets_and_records_one_settlement() {
        let app_state = AppState::new(&config()).unwrap();
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let mut betting = local_initial_table(AleoNetwork::Mock, &players, 22).unwrap();
        let deck = std::array::from_fn(|index| index as u8);

        // The native game uses street 3 for flop betting and street 4 for
        // turn/river betting; closing street 4 performs showdown and opens
        // the next hand.
        for expected_street in [3u8, 4] {
            let first_action = if betting.global.current_bet == 0 {
                BettingAction::Check
            } else {
                BettingAction::Call
            };
            let PreparedBettingAction::Continue(first) = betting
                .prepare_action(first_action, NativeField::from_u64(1))
                .unwrap()
            else {
                panic!("the first action of a round must continue betting")
            };
            let second_action = if first.post_state.global.current_bet == 0 {
                BettingAction::Check
            } else {
                BettingAction::Call
            };
            let PreparedBettingAction::Continue(second) = first
                .post_state
                .prepare_action(second_action, NativeField::from_u64(1))
                .unwrap()
            else {
                panic!("the second action of a round must continue betting")
            };
            let PreparedBettingAction::CheckRoundAdvance(closing) = second
                .post_state
                .prepare_action(BettingAction::Check, NativeField::from_u64(1))
                .unwrap()
            else {
                panic!("the third check must close the betting round")
            };
            let transition = post_server_action(
                &app_state,
                &PreparedBettingAction::CheckRoundAdvance(closing),
                deck,
            )
            .unwrap();
            let TablePhase::Betting(next) = transition.phase else {
                panic!("server mode must resolve the reveal synchronously")
            };
            assert_eq!(next.global.street, expected_street);
            assert!(transition.settlement.is_none());
            betting = next;
        }

        let PreparedBettingAction::Continue(first) = betting
            .prepare_action(BettingAction::Check, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("river action must continue betting")
        };
        let PreparedBettingAction::Continue(second) = first
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("river action must continue betting")
        };
        let PreparedBettingAction::CheckRoundAdvance(closing) = second
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(1))
            .unwrap()
        else {
            panic!("river check must close the betting round")
        };
        let transition = post_server_action(
            &app_state,
            &PreparedBettingAction::CheckRoundAdvance(closing),
            deck,
        )
        .unwrap();
        let TablePhase::Betting(next) = transition.phase else {
            panic!("server mode must start the next hand immediately")
        };
        assert_eq!(next.global.hand_id, 2);
        assert_eq!(next.global.street, 2);
        assert_eq!(next.global.call_seq, 0);
        assert!(matches!(
            transition.settlement.unwrap().status,
            SettlementStatus::Pending
        ));
    }
}
