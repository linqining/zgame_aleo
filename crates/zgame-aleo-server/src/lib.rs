//! Public HTTP boundary for the Aleo-native game service.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::Write,
    net::SocketAddr,
    path::{Path as StdPath, PathBuf},
    str::FromStr,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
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
    WalletAuth,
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
    extract::{Path, State},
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
use tower_http::cors::{AllowOrigin, CorsLayer};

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
    pub proving: Option<ProvingConfig>,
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
        let proving = ProvingConfig::from_env(
            &rpc_url,
            inclusion_observer_rpc_url.clone(),
            minimum_confirmations,
        )?;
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
            proving,
        })
    }
}

impl ProvingConfig {
    fn from_env(
        rpc_url: &str,
        inclusion_observer_rpc_url: Option<String>,
        minimum_confirmations: u32,
    ) -> Result<Option<Self>, ServerError> {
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
            if let Some(name) = related.iter().find(|name| std::env::var_os(name).is_some()) {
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
}

impl GameStore {
    fn open(snapshot_path: Option<PathBuf>) -> Result<Self, ServerError> {
        let Some(path) = snapshot_path else {
            return Ok(Self::default());
        };
        if !path.exists() {
            return Ok(Self {
                snapshot_path: Some(path),
                ..Self::default()
            });
        }
        let bytes = fs::read(&path).map_err(|error| ServerError::GameStore(error.to_string()))?;
        let snapshot = DurableGameSnapshot::try_from_slice(&bytes).map_err(|error| {
            ServerError::GameStore(format!("decode {}: {error}", path.display()))
        })?;
        if snapshot.schema_version != GAME_SNAPSHOT_SCHEMA_VERSION {
            return Err(ServerError::GameStore(format!(
                "unsupported game snapshot schema {}",
                snapshot.schema_version
            )));
        }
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
        })
    }

    fn next_nonce(&mut self) -> u64 {
        self.nonce = self.nonce.saturating_add(1);
        self.nonce
    }

    fn persist(&self) -> Result<(), String> {
        let Some(path) = &self.snapshot_path else {
            return Ok(());
        };
        let mut tables = self
            .tables
            .values()
            .map(TableRecord::to_durable)
            .collect::<Result<Vec<_>, _>>()?;
        tables.sort_by(|left, right| left.id.cmp(&right.id));
        let bytes = borsh::to_vec(&DurableGameSnapshot {
            schema_version: GAME_SNAPSHOT_SCHEMA_VERSION,
            nonce: self.nonce,
            tables,
        })
        .map_err(|error| format!("encode game snapshot: {error}"))?;
        let parent = path
            .parent()
            .ok_or_else(|| "game snapshot path has no parent".to_owned())?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let temporary = temporary_snapshot_path(path);
        let mut file = File::create(&temporary).map_err(|error| error.to_string())?;
        file.write_all(&bytes).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        fs::rename(&temporary, path).map_err(|error| error.to_string())?;
        File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| error.to_string())
    }
}

impl Default for GameStore {
    fn default() -> Self {
        Self {
            tables: HashMap::new(),
            previews: HashMap::new(),
            mock_jobs: HashMap::new(),
            nonce: 0,
            snapshot_path: None,
        }
    }
}

enum TablePhase {
    Betting(BettingTableState),
    Reveal(RevealTableState),
    Ready(ShowdownReadyTableState),
    Terminal(TerminalTableState),
}

struct TableRecord {
    id: String,
    players: Vec<String>,
    phase: TablePhase,
    deck: [u8; aleo_varuna::DECK_SIZE],
    last_job: Option<String>,
    chain: TableChainState,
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

const GAME_SNAPSHOT_SCHEMA_VERSION: u16 = 1;

#[derive(BorshSerialize, BorshDeserialize)]
struct DurableGameSnapshot {
    schema_version: u16,
    nonce: u64,
    tables: Vec<DurableTableRecord>,
}

#[derive(BorshSerialize, BorshDeserialize)]
struct DurableTableRecord {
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
        };
        Ok(DurableTableRecord {
            id: self.id.clone(),
            players: self.players.clone(),
            phase_kind,
            phase_bytes: phase_bytes.map_err(|error| error.to_string())?,
            deck: self.deck,
            last_job: self.last_job.clone(),
            chain: self.chain.clone(),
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
            other => return Err(format!("unknown durable table phase {other}")),
        };
        let logical = match &phase {
            TablePhase::Betting(state) => state.logical_head(),
            TablePhase::Reveal(state) => state.logical_head(),
            TablePhase::Ready(state) => state.logical_head(),
            TablePhase::Terminal(state) => state.logical_head(),
        }
        .map_err(|error| error.to_string())?;
        if hex::encode(logical.table_id) != value.id {
            return Err("durable table ID differs from its Aleo-native state".into());
        }
        if value.players.len()
            != usize::from(match &phase {
                TablePhase::Betting(state) => state.global.seat_capacity,
                TablePhase::Reveal(state) => state.global.seat_capacity,
                TablePhase::Ready(state) => state.global.seat_capacity,
                TablePhase::Terminal(state) => state.global.seat_capacity,
            })
        {
            return Err("durable player list differs from Aleo seat capacity".into());
        }
        if value.players.iter().any(String::is_empty) {
            return Err("durable player list contains an empty identity".into());
        }
        match &value.chain {
            TableChainState::Mock => {}
            TableChainState::Prepared { expected, call } => {
                expected.validate().map_err(|error| error.to_string())?;
                if expected.logical != logical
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
                if expected.logical != logical || transaction_id.is_empty() {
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
            players: value.players,
            phase,
            deck: value.deck,
            last_job: value.last_job,
            chain: value.chain,
        })
    }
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

#[derive(Clone)]
pub struct AppState {
    auth: Arc<WalletAuth>,
    network: AleoNetwork,
    rpc_url: String,
    inclusion_observer_rpc_url: Option<String>,
    minimum_confirmations: u32,
    betting_timeout_blocks: u32,
    reveal_timeout_blocks: u32,
    table_operator: Option<String>,
    table_creation_execution: Option<ExecutionConfig>,
    game: Arc<Mutex<GameStore>>,
    proving: Option<Arc<ProvingRuntime>>,
}

impl AppState {
    pub fn new(config: &ServerConfig) -> Result<Self, ServerError> {
        let table_operator = config
            .proving
            .as_ref()
            .and_then(|proving| proving.execution.as_ref())
            .map(|execution| executor_address(config.network, &execution.private_key))
            .transpose()?;
        let table_creation_execution = config
            .proving
            .as_ref()
            .and_then(|proving| proving.execution.clone());
        let game_snapshot = config
            .proving
            .as_ref()
            .map(|proving| proving.data_dir.join("game").join("game.borsh"));
        let game = Arc::new(Mutex::new(GameStore::open(game_snapshot)?));
        let proving = config
            .proving
            .as_ref()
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
            table_operator,
            table_creation_execution,
            game,
            proving,
        })
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ProvingStatus {
    enabled: bool,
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
        .route("/api/aleo/tables", post(create_table))
        .route("/api/aleo/tables/:table_id", get(get_table))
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
            "/api/aleo/tables/:table_id/actions/submit",
            post(submit_action),
        )
        .route("/api/aleo/jobs/:job_id", get(get_job))
        .with_state(AppState::new(config)?)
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
    axum::serve(listener, router(&config)?).await?;
    Ok(())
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
            workers: Vec::new(),
            submission: None,
        },
    }))
}

#[derive(Debug, Deserialize)]
struct CreateTableRequest {
    #[serde(default)]
    players: Vec<String>,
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
}

#[derive(Debug, Serialize)]
struct TableResponse {
    id: String,
    phase: &'static str,
    hand_id: u32,
    call_seq: u32,
    street: u8,
    current_turn: Option<String>,
    current_bet: u64,
    min_raise: u64,
    pot: u64,
    seats: Vec<SeatResponse>,
    available_actions: Vec<&'static str>,
    last_job: Option<String>,
    chain_status: &'static str,
    creation_call: Option<AleoCallResponse>,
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
    let mut game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let nonce = game.next_nonce();
    let deck = shuffled_deck();
    let betting = local_initial_table_with_deck_and_timeouts(
        state.network,
        &players,
        nonce,
        deck,
        state.betting_timeout_blocks,
        state.reveal_timeout_blocks,
    )?;
    let id = field_hex(betting.global.table_id)?;
    let chain = if state.network == AleoNetwork::Mock {
        TableChainState::Mock
    } else {
        let operator = state.table_operator.as_deref().unwrap_or(&claims.address);
        let (expected, call) = table_creation_call(&betting, operator, nonce)?;
        TableChainState::Prepared { expected, call }
    };
    let record = TableRecord {
        id: id.clone(),
        players,
        phase: TablePhase::Betting(betting),
        deck,
        last_job: None,
        chain,
    };
    let response = table_response(&record)?;
    game.tables.insert(id, record);
    game.persist().map_err(ApiError::internal)?;
    Ok(Json(response))
}

async fn get_table(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<TableResponse>, ApiError> {
    authorize_headers(&state, &headers)?;
    let table_id = canonical_table_id(&table_id)?;
    let game = state
        .game
        .lock()
        .map_err(|_| ApiError::unavailable("game state lock is poisoned"))?;
    let table = game
        .tables
        .get(&table_id)
        .ok_or_else(|| ApiError::not_found("Aleo table was not found"))?;
    Ok(Json(table_response(table)?))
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
    game.persist().map_err(ApiError::internal)?;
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
    let (expected, call) = {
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
    game.persist().map_err(ApiError::internal)?;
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
            game.persist().map_err(ApiError::internal)?;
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

async fn preview_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<ActionRequest>,
) -> Result<Json<ActionPreviewResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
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

async fn submit_action(
    State(state): State<AppState>,
    Path(table_id): Path<String>,
    headers: HeaderMap,
    Json(request): Json<SubmitActionRequest>,
) -> Result<Json<SubmitActionResponse>, ApiError> {
    let claims = authorize_headers(&state, &headers)?;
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
    };
    if current_head != prepared_pre_head(&preview.prepared) {
        return Err(ApiError::conflict(
            "table head changed after the action preview was issued",
        ));
    }
    let address_field = player_address_field(state.network, &claims.address)?;
    let authorization = ActorAuthorization {
        address: claims.address.clone(),
        address_field: field_digest(address_field)?,
        signature: request.signature.clone(),
    };
    match state.network {
        AleoNetwork::Mock => {
            if request.signature != mock_action_signature(&claims.address, &preview.message) {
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
        request.signature.as_bytes(),
    ]);
    let job_id = hex::encode(job_digest);
    if state.network != AleoNetwork::Mock {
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
    table.phase = post_action_phase(&state, &preview.prepared, table.deck)?;
    table.last_job = Some(job_id.clone());
    if state.network != AleoNetwork::Mock
        && let Some(followup_job) = enqueue_bounded_followup(&state, table, followup_nonce)?
    {
        table.last_job = Some(followup_job);
    }
    let response = table_response(table)?;
    if state.network == AleoNetwork::Mock {
        game.mock_jobs.insert(
            job_id.clone(),
            StoredJob {
                relation,
                status: "finalized".into(),
                error: None,
            },
        );
    }
    game.persist().map_err(ApiError::internal)?;
    Ok(Json(SubmitActionResponse {
        job_id,
        status: if state.network == AleoNetwork::Mock {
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
    if state.network == AleoNetwork::Mock {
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

fn resolve_mock_terminal(
    state: &AppState,
    terminal: &TerminalTableState,
    deck: [u8; aleo_varuna::DECK_SIZE],
) -> Result<TablePhase, ApiError> {
    let next_manifest = relation_manifest(state, RelationKind::NextHand)?;
    let table_bytes = field_digest(terminal.global.table_id)?;
    let lineage = NativeField::from_u64(nonzero_hash_u64(&[
        b"zgame-aleo/mock-next-hand-lineage-v1",
        &table_bytes,
        &terminal.global.hand_id.to_le_bytes(),
    ]));
    terminal
        .prepare_next_hand(lineage, deck, next_manifest)
        .map(|next| TablePhase::Betting(next.post_state))
        .map_err(|error| ApiError::internal(error.to_string()))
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
    if reveal.global.street < 5 {
        let manifest = relation_manifest(state, RelationKind::RevealComplete)?;
        let revealed = reveal
            .prepare_reveal_complete(deck, manifest)
            .map_err(|error| ApiError::internal(error.to_string()))?;
        return Ok(TablePhase::Betting(revealed.post_state));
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
    let next_manifest = relation_manifest(state, RelationKind::NextHand)?;
    let table_bytes = field_digest(terminal.post_state.global.table_id)?;
    let hand_bytes = terminal.post_state.global.hand_id.to_le_bytes();
    let lineage = NativeField::from_u64(nonzero_hash_u64(&[
        b"zgame-aleo/mock-next-hand-lineage-v1",
        &table_bytes,
        &hand_bytes,
    ]));
    let next = terminal
        .post_state
        .prepare_next_hand(lineage, deck, next_manifest)
        .map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(TablePhase::Betting(next.post_state))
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
                phase: "betting",
                hand_id: state.global.hand_id,
                call_seq: state.global.call_seq,
                street: state.global.street,
                current_turn,
                current_bet: state.global.current_bet,
                min_raise: state.global.min_raise,
                pot: state.global.pot,
                seats: betting_seats(table, state),
                available_actions,
                last_job: table.last_job.clone(),
                chain_status,
                creation_call: creation_call.clone(),
            })
        }
        TablePhase::Reveal(state) => Ok(TableResponse {
            id: table.id.clone(),
            phase: "reveal",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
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
                    }
                })
                .collect(),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call: creation_call.clone(),
        }),
        TablePhase::Ready(state) => Ok(TableResponse {
            id: table.id.clone(),
            phase: "showdown_ready",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
            seats: response_seats(table, &state.seats),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call: creation_call.clone(),
        }),
        TablePhase::Terminal(state) => Ok(TableResponse {
            id: table.id.clone(),
            phase: "terminal",
            hand_id: state.global.hand_id,
            call_seq: state.global.call_seq,
            street: state.global.street,
            current_turn: None,
            current_bet: state.global.current_bet,
            min_raise: state.global.min_raise,
            pot: state.global.pot,
            seats: response_seats(table, &state.seats),
            available_actions: Vec::new(),
            last_job: table.last_job.clone(),
            chain_status,
            creation_call,
        }),
    }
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

fn local_initial_table_with_deck_and_timeouts(
    network: AleoNetwork,
    players: &[String],
    nonce: u64,
    deck: [u8; aleo_varuna::DECK_SIZE],
    betting_timeout_blocks: u32,
    reveal_timeout_blocks: u32,
) -> Result<BettingTableState, ApiError> {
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
        seats[index] = SeatOpening {
            address_commitment: player_address_field(network, address)?,
            key_commitment: NativeField::from_u64(nonzero_hash_u64(&[
                b"zgame-aleo/seat-key-v1",
                address.as_bytes(),
            ])),
            stack: 95,
            bet: 5,
            total_bet: 5,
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
        current_turn: 0,
        seat_capacity: 3,
        button: 2,
        acted_mask: 0,
        occupied_mask: participant_mask,
        live_mask: participant_mask,
        active_mask: participant_mask,
        matched_mask: participant_mask,
        dealt_mask: participant_mask,
        deck_contributor_mask: participant_mask,
        current_bet: 5,
        min_raise: 5,
        pot: 0,
        chip_pool: 300,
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
        bets: [5, 5, 5, 0, 0, 0, 0, 0, 0],
        lifecycle: BettingLifecycle {
            table_id: table,
            hand_id: 1,
            call_seq: 0,
            street: 2,
            current_turn: 0,
            deadline_subject: 0,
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
            proving: None,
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
        address: &str,
        kind: &str,
    ) -> serde_json::Value {
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/preview"))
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
        let preview: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let message = hex::decode(preview["message_hex"].as_str().unwrap()).unwrap();
        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/submit"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "preview_id": preview["preview_id"],
                            "signature": mock_action_signature(address, &message),
                        })
                        .to_string(),
                    ))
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
                players: players.clone(),
                phase: TablePhase::Betting(betting),
                deck: std::array::from_fn(|index| index as u8),
                last_job: Some("durable-job".into()),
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
            players,
            phase: TablePhase::Betting(state),
            deck: std::array::from_fn(|index| index as u8),
            last_job: None,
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
    fn explorer_field_table_id_maps_to_the_coordinator_key() {
        assert_eq!(
            canonical_table_id("145045478427176172933208819094996480851field").unwrap(),
            "53738916ba9a797f3f8c7e9036be1e6d00000000000000000000000000000000"
        );
    }

    #[tokio::test]
    async fn mock_wallet_signs_server_generated_action_bytes_and_advances_native_state() {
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
                .contains(&serde_json::json!("check"))
        );

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/preview"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"kind":"check"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let preview: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(preview["relation"], "check_continue");
        let preview_id = preview["preview_id"].as_str().unwrap();
        let message = hex::decode(preview["message_hex"].as_str().unwrap()).unwrap();
        let signature = mock_action_signature("mock:alice", &message);

        let response = app
            .clone()
            .oneshot(
                Request::post(format!("/api/aleo/tables/{table_id}/actions/submit"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        serde_json::json!({
                            "preview_id": preview_id,
                            "signature": signature,
                        })
                        .to_string(),
                    ))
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
        let job_id = submitted["job_id"].as_str().unwrap();

        let response = app
            .oneshot(
                Request::get(format!("/api/aleo/jobs/{job_id}"))
                    .header(header::AUTHORIZATION, format!("Bearer {token}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let job: serde_json::Value =
            serde_json::from_slice(&to_bytes(response.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        assert_eq!(job["relation"], "check_continue");
        assert_eq!(job["status"], "finalized");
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
    }

    #[test]
    fn local_opening_preserves_chip_conservation_across_round_and_reveal() {
        let players = vec!["mock:alice".into(), "mock:bob".into(), "mock:carol".into()];
        let state = local_initial_table(AleoNetwork::Mock, &players, 1).unwrap();
        assert_eq!(state.global.pot, 0);
        let PreparedBettingAction::Continue(alice) = state
            .prepare_action(BettingAction::Check, NativeField::from_u64(10_001))
            .unwrap()
        else {
            panic!("first check must stay in the betting relation")
        };
        let PreparedBettingAction::Continue(bob) = alice
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(10_001))
            .unwrap()
        else {
            panic!("second check must stay in the betting relation")
        };
        let PreparedBettingAction::CheckRoundAdvance(carol) = bob
            .post_state
            .prepare_action(BettingAction::Check, NativeField::from_u64(10_006))
            .unwrap()
        else {
            panic!("third check must close the round")
        };
        let revealed = carol
            .post_state
            .prepare_reveal_complete(
                std::array::from_fn(|index| index as u8),
                NativeField::from_u64(10_008),
            )
            .unwrap();
        assert_eq!(revealed.post_state.global.street, 3);
        assert_eq!(revealed.post_state.global.pot, 15);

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
}
