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
    load_bootstrap_verifying_keys, relation_specs, AleoDeploymentManifest, BootstrapVerifyingKeys,
    BETTING_BET_PROGRAM, BETTING_PROGRAM, BETTING_RAISE_PROGRAM, BETTING_REVEAL_PROGRAM,
    PRODUCT_RELATIONS, ROUND_CALL_PROGRAM, ROUND_CHECK_PROGRAM, ROUND_FOLD_PROGRAM,
    SETTLEMENT_NEXT_HAND_PROGRAM, SETTLEMENT_SHOWDOWN_READY_PROGRAM,
    SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM, SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM,
    SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM, SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM,
    SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM, STATE_PROGRAM,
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
    let verifying_keys =
        load_bootstrap_verifying_keys(&manifest, &keys_dir).map_err(|error| error.to_string())?;
    require_product_relations(&manifest)?;
    let manifest_path = manifest_path
        .canonicalize()
        .map_err(|error| format!("canonicalize manifest path: {error}"))?;
    let keys_dir = keys_dir
        .canonicalize()
        .map_err(|error| format!("canonicalize key directory: {error}"))?;
    let plan = render_plan(
        &manifest,
        &verifying_keys,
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
    bootstrap_keys: &BTreeMap<RelationKind, BootstrapVerifyingKeys>,
    artifact_digest: [u8; 32],
    manifest_path: &Path,
    keys_dir: &Path,
) -> Result<String, String> {
    let verifier_program_addresses = [
        BETTING_PROGRAM,
        BETTING_RAISE_PROGRAM,
        BETTING_BET_PROGRAM,
        BETTING_REVEAL_PROGRAM,
        ROUND_CHECK_PROGRAM,
        ROUND_CALL_PROGRAM,
        ROUND_FOLD_PROGRAM,
        SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM,
        SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM,
        SETTLEMENT_NEXT_HAND_PROGRAM,
        SETTLEMENT_SHOWDOWN_READY_PROGRAM,
        SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM,
        SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM,
        SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM,
    ]
    .into_iter()
    .map(|id| {
        ProgramID::<MainnetV0>::from_str(id)
            .and_then(|program| program.to_address())
            .map(|address| (id, address))
            .map_err(|error| format!("derive verifier program address for {id}: {error}"))
    })
    .collect::<Result<BTreeMap<_, _>, _>>()?;
    let mut verifying_keys = BTreeMap::new();
    for relation in &manifest.relations {
        let artifact = &bootstrap_keys
            .get(&relation.relation)
            .ok_or_else(|| format!("missing verifying key for {:?}", relation.relation))?
            .verifying_key;
        if artifact.bytes.len() != VK_BYTES {
            return Err(format!(
                "{:?} verifying key is {} bytes, expected {VK_BYTES}",
                relation.relation,
                artifact.bytes.len()
            ));
        }
        verifying_keys.insert(relation.relation, artifact.bytes.clone());
        if let Some(overlay) = bootstrap_keys
            .get(&relation.relation)
            .expect("verifying key was loaded above")
            .overlay_verifying_key
            .as_ref()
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
        let artifact = bootstrap_keys
            .get(&relation)
            .ok_or_else(|| format!("missing verifying key for {relation:?}"))?
            .overlay_verifying_key
            .as_ref()
            .ok_or_else(|| format!("missing overlay verifying key for {relation:?}"))?;
        Ok(leo_byte_array(&artifact.bytes))
    };
    let zero_key = leo_byte_array(&[0u8; VK_BYTES]);
    let initialize_betting_core = [
        key(RelationKind::CheckContinue)?,
        key(RelationKind::CallContinue)?,
        key(RelationKind::FoldContinue)?,
    ];
    let initialize_betting_raise = key(RelationKind::RaiseContinue)?;
    let initialize_betting_bet = key(RelationKind::BetContinue)?;
    let initialize_betting_reveal = key(RelationKind::RevealComplete)?;
    let initialize_round_check = [
        key(RelationKind::CheckRoundAdvance)?,
        overlay_key(RelationKind::CheckRoundAdvance)?,
    ];
    let initialize_round_call = [
        key(RelationKind::CallRoundAdvance)?,
        overlay_key(RelationKind::CallRoundAdvance)?,
    ];
    let initialize_round_fold = key(RelationKind::FoldUncontestedTerminal)?;
    let initialize_timeout_continue = verifying_keys
        .get(&RelationKind::BettingTimeoutContinue)
        .map(|bytes| leo_byte_array(bytes))
        .unwrap_or_else(|| zero_key.clone());
    let initialize_timeout_terminal = verifying_keys
        .get(&RelationKind::BettingTimeoutTerminal)
        .map(|bytes| leo_byte_array(bytes))
        .unwrap_or_else(|| zero_key.clone());
    let initialize_next_hand = key(RelationKind::NextHand)?;
    let initialize_showdown_ready = key(RelationKind::ShowdownReady)?;
    let initialize_showdown_ready_rit = key(RelationKind::ShowdownReadyRit)?;
    let initialize_showdown_terminal = key(RelationKind::ShowdownTerminal)?;
    let initialize_showdown_terminal_rit = key(RelationKind::ShowdownTerminalRit)?;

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
        "# betting_raise_program_digest={}\n# betting_bet_program_digest={}\n# betting_reveal_program_digest={}\n\n",
        hex::encode(manifest.betting_raise_program_digest),
        hex::encode(manifest.betting_bet_program_digest),
        hex::encode(manifest.betting_reveal_program_digest),
    ));
    output.push_str(&format!(
        "# round_check_program_digest={}\n# round_call_program_digest={}\n# round_fold_program_digest={}\n# settlement_timeout_continue_program_digest={}\n# settlement_timeout_terminal_program_digest={}\n# settlement_next_hand_program_digest={}\n# settlement_showdown_ready_program_digest={}\n# settlement_showdown_ready_rit_program_digest={}\n# settlement_showdown_terminal_program_digest={}\n# settlement_showdown_terminal_rit_program_digest={}\n\n",
        hex::encode(manifest.round_check_program_digest),
        hex::encode(manifest.round_call_program_digest),
        hex::encode(manifest.round_fold_program_digest),
        hex::encode(manifest.settlement_timeout_continue_program_digest),
        hex::encode(manifest.settlement_timeout_terminal_program_digest),
        hex::encode(manifest.settlement_next_hand_program_digest),
        hex::encode(manifest.settlement_showdown_ready_program_digest),
        hex::encode(manifest.settlement_showdown_ready_rit_program_digest),
        hex::encode(manifest.settlement_showdown_terminal_program_digest),
        hex::encode(manifest.settlement_showdown_terminal_rit_program_digest),
    ));
    output.push_str("# 1. Deploy programs in this order with the same Testnet admin account:\n");
    output.push_str(&format!("#    {STATE_PROGRAM}\n"));
    output.push_str(&format!(
        "#    {BETTING_PROGRAM}\n#    {BETTING_RAISE_PROGRAM}\n#    {BETTING_BET_PROGRAM}\n#    {BETTING_REVEAL_PROGRAM}\n#    {ROUND_CHECK_PROGRAM}\n#    {ROUND_CALL_PROGRAM}\n#    {ROUND_FOLD_PROGRAM}\n#    {SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM}\n#    {SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM}\n#    {SETTLEMENT_NEXT_HAND_PROGRAM}\n#    {SETTLEMENT_SHOWDOWN_READY_PROGRAM}\n#    {SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM}\n#    {SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM}\n#    {SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM}\n\n"
    ));
    output.push_str("# 2. Initialize state admin:\n");
    output.push_str(&format!("leo execute {STATE_PROGRAM}::initialize_state_v1 --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"));
    output.push_str(&format!(
        "leo execute {BETTING_PROGRAM}::initialize_betting_core_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_betting_core.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {BETTING_RAISE_PROGRAM}::initialize_betting_raise_v1 {initialize_betting_raise} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
    ));
    output.push_str(&format!(
        "leo execute {BETTING_BET_PROGRAM}::initialize_betting_bet_v1 {initialize_betting_bet} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
    ));
    output.push_str(&format!(
        "leo execute {BETTING_REVEAL_PROGRAM}::initialize_betting_reveal_v1 {initialize_betting_reveal} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
    ));
    output.push_str(&format!(
        "leo execute {ROUND_CHECK_PROGRAM}::initialize_round_check_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_round_check.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {ROUND_CALL_PROGRAM}::initialize_round_call_v1 {} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
        initialize_round_call.join(" ")
    ));
    output.push_str(&format!(
        "leo execute {ROUND_FOLD_PROGRAM}::initialize_round_fold_v1 {initialize_round_fold} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n",
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM}::init_toc_v1 {initialize_timeout_continue} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM}::init_tot_v1 {initialize_timeout_terminal} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_NEXT_HAND_PROGRAM}::init_nex_v1 {initialize_next_hand} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_SHOWDOWN_READY_PROGRAM}::init_srd_v1 {initialize_showdown_ready} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM}::init_srr_v1 {initialize_showdown_ready_rit} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM}::init_std_v1 {initialize_showdown_terminal} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
    ));
    output.push_str(&format!(
        "leo execute {SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM}::init_str_v1 {initialize_showdown_terminal_rit} --network testnet --endpoint \"$ZGAME_ALEO_RPC_URL\" --private-key \"$ZGAME_ALEO_EXECUTOR_PRIVATE_KEY\" --broadcast -y\n\n"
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
        let program_address = verifier_program_addresses
            .get(spec.leo_program)
            .ok_or_else(|| format!("unsupported verifier program {}", spec.leo_program))?;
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
    output.push_str(&format!(
        "#    {BETTING_RAISE_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {BETTING_BET_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {BETTING_REVEAL_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {ROUND_CHECK_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {ROUND_CALL_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {ROUND_FOLD_PROGRAM}/initialized[0u8] = true\n"
    ));
    output.push_str(&format!(
        "#    {SETTLEMENT_TIMEOUT_CONTINUE_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_TIMEOUT_TERMINAL_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_NEXT_HAND_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_SHOWDOWN_READY_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_SHOWDOWN_READY_RIT_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_SHOWDOWN_TERMINAL_PROGRAM}/initialized[0u8] = true\n#    {SETTLEMENT_SHOWDOWN_TERMINAL_RIT_PROGRAM}/initialized[0u8] = true\n"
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
