use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
    str::FromStr,
};

use aleo_coordinator::{AuthorityPolicy, EffectKind, RelationKind};
use aleo_deployment::{
    AleoDeploymentManifest, AuthenticatedDeploymentRegistry, BETTING_AMOUNT_PROGRAM, BETTING_PROGRAM, PRODUCT_RELATIONS,
    ROUND_PROGRAM, SETTLEMENT_PROGRAM, STATE_PROGRAM, relation_specs,
};
use aleo_varuna::NativeField;
use snarkvm_console::{network::MainnetV0, prelude::FromBytes, program::ProgramID};

const VK_BYTES: usize = 673;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [manifest_path, keys_dir, output] = args.as_slice() else {
        return Err(
            "usage: deployment_bootstrap <deployment-manifest> <authenticated-key-directory> <new-plan-path>"
                .into(),
        );
    };
    let manifest_path = PathBuf::from(manifest_path);
    let keys_dir = PathBuf::from(keys_dir);
    let output = PathBuf::from(output);
    let bytes = fs::read(&manifest_path)
        .map_err(|error| format!("read manifest {}: {error}", manifest_path.display()))?;
    let manifest = AleoDeploymentManifest::decode(&bytes).map_err(|error| error.to_string())?;
    let artifact_digest = manifest
        .artifact_digest()
        .map_err(|error| error.to_string())?;
    let registry =
        AuthenticatedDeploymentRegistry::load(&manifest_path, &keys_dir, artifact_digest)
            .map_err(|error| error.to_string())?;
    require_product_relations(&manifest)?;
    let manifest_path = manifest_path
        .canonicalize()
        .map_err(|error| format!("canonicalize manifest path: {error}"))?;
    let keys_dir = keys_dir
        .canonicalize()
        .map_err(|error| format!("canonicalize key directory: {error}"))?;
    let plan = render_plan(
        &manifest,
        &registry,
        artifact_digest,
        &manifest_path,
        &keys_dir,
    )?;
    write_new(&output, plan.as_bytes())?;
    println!("bootstrap_plan={}", output.display());
    println!("artifact_digest={}", hex::encode(artifact_digest));
    Ok(())
}

fn require_product_relations(manifest: &AleoDeploymentManifest) -> Result<(), String> {
    let deployed = manifest
        .relations
        .iter()
        .map(|relation| relation.relation)
        .collect::<Vec<_>>();
    let missing = PRODUCT_RELATIONS
        .iter()
        .filter(|relation| !deployed.contains(relation))
        .copied()
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "manifest is missing product relations required by the normal game flow: {missing:?}"
        ))
    }
}

fn render_plan(
    manifest: &AleoDeploymentManifest,
    registry: &AuthenticatedDeploymentRegistry,
    artifact_digest: [u8; 32],
    manifest_path: &Path,
    keys_dir: &Path,
) -> Result<String, String> {
    let betting_address = ProgramID::<MainnetV0>::from_str(BETTING_PROGRAM)
        .and_then(|program| program.to_address())
        .map_err(|error| format!("derive betting program address: {error}"))?;
    let betting_amount_address = ProgramID::<MainnetV0>::from_str(BETTING_AMOUNT_PROGRAM)
        .and_then(|program| program.to_address())
        .map_err(|error| format!("derive betting amount program address: {error}"))?;
    let round_address = ProgramID::<MainnetV0>::from_str(ROUND_PROGRAM)
        .and_then(|program| program.to_address())
        .map_err(|error| format!("derive round program address: {error}"))?;
    let settlement_address = ProgramID::<MainnetV0>::from_str(SETTLEMENT_PROGRAM)
        .and_then(|program| program.to_address())
        .map_err(|error| format!("derive settlement program address: {error}"))?;
    let mut verifying_keys = BTreeMap::new();
    for relation in &manifest.relations {
        let artifact = registry
            .load_verifying_key(relation.relation)
            .map_err(|error| error.to_string())?;
        if artifact.bytes.len() != VK_BYTES {
            return Err(format!(
                "{:?} verifying key is {} bytes, expected {VK_BYTES}",
                relation.relation,
                artifact.bytes.len()
            ));
        }
        verifying_keys.insert(relation.relation, artifact.bytes);
        if let Some(overlay) = registry
            .load_overlay_verifying_key(relation.relation)
            .map_err(|error| error.to_string())?
        {
            if overlay.bytes.len() != VK_BYTES {
                return Err(format!(
                    "{:?} overlay verifying key is {} bytes, expected {VK_BYTES}",
                    relation.relation,
                    overlay.bytes.len()
                ));
            }
        }
    }

    let key = |relation| {
        verifying_keys
            .get(&relation)
            .map(|bytes| leo_byte_array(bytes))
            .ok_or_else(|| format!("missing verifying key for {relation:?}"))
    };
    let overlay_key = |relation| -> Result<String, String> {
        let artifact = registry
            .load_overlay_verifying_key(relation)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| format!("missing overlay verifying key for {relation:?}"))?;
        Ok(leo_byte_array(&artifact.bytes))
    };
    let zero_key = leo_byte_array(&[0u8; VK_BYTES]);
    let initialize_betting_core = [
        key(RelationKind::CheckContinue)?,
        key(RelationKind::CallContinue)?,
        key(RelationKind::FoldContinue)?,
    ];
    let initialize_betting_amount = [
        key(RelationKind::RaiseContinue)?,
        key(RelationKind::BetContinue)?,
        key(RelationKind::RevealComplete)?,
    ];
    let initialize_round = [
        key(RelationKind::CheckRoundAdvance)?,
        overlay_key(RelationKind::CheckRoundAdvance)?,
        key(RelationKind::CallRoundAdvance)?,
        overlay_key(RelationKind::CallRoundAdvance)?,
        key(RelationKind::FoldUncontestedTerminal)?,
    ];
    let initialize_settlement = [
        verifying_keys
            .get(&RelationKind::BettingTimeoutContinue)
            .map(|bytes| leo_byte_array(bytes))
            .unwrap_or_else(|| zero_key.clone()),
        verifying_keys
            .get(&RelationKind::BettingTimeoutTerminal)
            .map(|bytes| leo_byte_array(bytes))
            .unwrap_or_else(|| zero_key.clone()),
        key(RelationKind::NextHand)?,
        key(RelationKind::ShowdownTerminal)?,
        key(RelationKind::ShowdownReady)?,
        key(RelationKind::ShowdownReadyRit)?,
        key(RelationKind::ShowdownTerminalRit)?,
    ];

    let mut output = String::new();
    output.push_str("# zgame_aleo Testnet bootstrap plan v1\n");
    output.push_str("# Generated from authenticated PK/VK artifacts. Do not edit VK arrays.\n\n");
    output.push_str(&format!(
        "ZGAME_ALEO_DEPLOYMENT_DIGEST={}\n",
        hex::encode(artifact_digest)
    ));
    output.push_str(&format!(
        "ZGAME_ALEO_DEPLOYMENT_MANIFEST={}\n",
        shell_quote(&manifest_path.display().to_string())
    ));
    output.push_str(&format!(
        "ZGAME_ALEO_KEYS_DIR={}\n",
        shell_quote(&keys_dir.display().to_string())
    ));
    output.push_str(&format!(
        "ZGAME_ALEO_PROVER_RELATIONS={}\n\n",
        PRODUCT_RELATIONS
            .iter()
            .map(|relation| relation_name(*relation))
            .collect::<Vec<_>>()
            .join(",")
    ));
    output.push_str(&format!(
        "# state_program_digest={}\n",
        hex::encode(manifest.state_program_digest)
    ));
    output.push_str(&format!(
        "# betting_program_digest={}\n\n",
        hex::encode(manifest.betting_program_digest)
    ));
    output.push_str(&format!(
        "# betting_amount_program_digest={}\n\n",
        hex::encode(manifest.betting_amount_program_digest)
    ));
    output.push_str(&format!(
        "# round_program_digest={}\n# settlement_program_digest={}\n\n",
        hex::encode(manifest.round_program_digest),
        hex::encode(manifest.settlement_program_digest)
    ));
    output.push_str("# 1. Deploy programs in this order with the same Testnet admin account:\n");
    output.push_str(&format!("#    {STATE_PROGRAM}\n"));
    output.push_str(&format!(
        "#    {BETTING_PROGRAM}\n#    {BETTING_AMOUNT_PROGRAM}\n#    {ROUND_PROGRAM}\n#    {SETTLEMENT_PROGRAM}\n\n"
    ));
    output.push_str("# 2. Initialize state admin:\n");
    output.push_str(&format!("leo execute {STATE_PROGRAM}::initialize_state_v1 --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"));
    output.push_str(&format!(
        "leo execute {BETTING_PROGRAM}::initialize_betting_core_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_betting_core.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {BETTING_AMOUNT_PROGRAM}::initialize_betting_amount_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_betting_amount.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {ROUND_PROGRAM}::initialize_round_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_round.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_PROGRAM}::initialize_settlement_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_settlement.join(" ")
    ));
    output.push_str(&format!(
        "# 4. Register every parent circuit with its exact verifier-program address.\n"
    ));
    for relation in &manifest.relations {
        if !PRODUCT_RELATIONS.contains(&relation.relation) {
            continue;
        }
        let spec = relation_specs()
            .iter()
            .find(|spec| spec.relation == relation.relation)
            .ok_or_else(|| format!("missing relation spec for {:?}", relation.relation))?;
        let program_address = match spec.leo_program {
            BETTING_PROGRAM => betting_address,
            BETTING_AMOUNT_PROGRAM => betting_amount_address,
            ROUND_PROGRAM => round_address,
            SETTLEMENT_PROGRAM => settlement_address,
            other => return Err(format!("unsupported verifier program {other}")),
        };
        output.push_str(&format!(
            "leo execute {STATE_PROGRAM}::register_relation_binding_v1 {} {} {}u8 {}u8 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n",
            field_text(relation.circuit_id)?,
            program_address,
            effect_code(relation.effect_kind),
            authority_code(relation.authority_policy),
            field_text(relation.manifest_digest)?,
        ));
    }
    output.push_str(
        "\n# 5. Verify these mappings through the Explorer before starting the server:\n",
    );
    output.push_str(&format!("#    {STATE_PROGRAM}/initialized[0u8] = true\n"));
    output.push_str(&format!("#    {BETTING_PROGRAM}/initialized[0u8] = true\n"));
    output.push_str(&format!("#    {BETTING_AMOUNT_PROGRAM}/initialized[0u8] = true\n"));
    output.push_str(&format!("#    {ROUND_PROGRAM}/initialized[0u8] = true\n"));
    output.push_str(&format!(
        "#    {SETTLEMENT_PROGRAM}/initialized[0u8] = true\n"
    ));
    for relation in &manifest.relations {
        if PRODUCT_RELATIONS.contains(&relation.relation) {
            output.push_str(&format!(
                "#    {STATE_PROGRAM}/relation_binding_set[{}] = true ({:?})\n",
                field_text(relation.circuit_id)?,
                relation.relation
            ));
        }
    }
    Ok(output)
}

fn leo_byte_array(bytes: &[u8]) -> String {
    shell_quote(&format!(
        "[{}]",
        bytes
            .iter()
            .map(|byte| format!("{byte}u8"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn field_text(digest: [u8; 32]) -> Result<String, String> {
    NativeField::from_bytes_le(&digest)
        .map(|field| field.to_string())
        .map_err(|error| format!("decode manifest field: {error}"))
}

const fn effect_code(effect: EffectKind) -> u8 {
    effect as u8
}

const fn authority_code(authority: AuthorityPolicy) -> u8 {
    authority as u8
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
        RelationKind::FoldUncontestedTerminal => "fold_uncontested_terminal",
        RelationKind::ShowdownReady => "showdown_ready",
        RelationKind::ShowdownReadyRit => "showdown_ready_rit",
        RelationKind::ShowdownTerminal => "showdown_terminal",
        RelationKind::ShowdownTerminalRit => "showdown_terminal_rit",
        RelationKind::NextHand => "next_hand",
        RelationKind::BettingTimeoutContinue => "betting_timeout_continue",
        RelationKind::BettingTimeoutTerminal => "betting_timeout_terminal",
    }
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("create plan directory {}: {error}", parent.display()))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create new bootstrap plan {}: {error}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("persist bootstrap plan {}: {error}", path.display()))
}
