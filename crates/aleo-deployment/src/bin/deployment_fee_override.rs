//! Build a Testnet deployment transaction with an explicit base fee.
//!
//! The Testnet fee schedule can temporarily run ahead of the public Leo CLI.
//! This tool leaves deployment synthesis to snarkVM, then replaces only the
//! public `credits.aleo/fee_public` authorization with a caller-selected base
//! fee. The resulting transaction is canonical and can be broadcast through a
//! normal Aleo REST endpoint.

use std::{fs, path::PathBuf, str::FromStr};

use rand10::rng;
use snarkvm_console::{
    account::PrivateKey,
    network::{Network, TestnetV0},
    program::StatePath,
    types::Field,
};
use snarkvm_ledger_block::Transaction;
use snarkvm_ledger_query::{QueryTrait, RestQuery};
use snarkvm_ledger_store::{ConsensusStore, helpers::memory::ConsensusMemory};
use snarkvm_synthesizer::VM;
use snarkvm_synthesizer_program::Program;

const DEFAULT_TESTNET_ENDPOINT: &str = "https://api.explorer.provable.com/v1";

/// snarkVM 4.7 asks for state paths even for an empty public-fee commitment
/// set. The public endpoint correctly has no path for that request, so avoid
/// issuing an invalid `statePaths?commitments=` request while preserving normal
/// REST behavior for every non-empty query.
struct PublicTestnetQuery(RestQuery<TestnetV0>);

impl QueryTrait<TestnetV0> for PublicTestnetQuery {
    fn current_state_root(&self) -> anyhow::Result<<TestnetV0 as Network>::StateRoot> {
        self.0.current_state_root()
    }

    fn get_state_path_for_commitment(
        &self,
        commitment: &Field<TestnetV0>,
    ) -> anyhow::Result<StatePath<TestnetV0>> {
        self.0.get_state_path_for_commitment(commitment)
    }

    fn get_state_paths_for_commitments(
        &self,
        commitments: &[Field<TestnetV0>],
    ) -> anyhow::Result<Vec<StatePath<TestnetV0>>> {
        if commitments.is_empty() {
            Ok(Vec::new())
        } else {
            self.0.get_state_paths_for_commitments(commitments)
        }
    }

    fn current_block_height(&self) -> anyhow::Result<u32> {
        self.0.current_block_height()
    }
}

fn main() -> Result<(), String> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let [
        program_path,
        private_key_path,
        base_fee,
        output_path,
        dependencies @ ..,
    ] = args.as_slice()
    else {
        return Err(
            "usage: deployment_fee_override <program.aleo> <private-key-file> <base-fee-microcredits> <new-output-transaction.json> [confirmed-dependency-transaction.json ...]".into(),
        );
    };
    let base_fee = base_fee
        .to_string_lossy()
        .parse::<u64>()
        .map_err(|error| format!("base fee must be a u64: {error}"))?;
    if base_fee == 0 {
        return Err("base fee must be nonzero".into());
    }

    let program_path = PathBuf::from(program_path);
    let private_key_path = PathBuf::from(private_key_path);
    let output_path = PathBuf::from(output_path);
    if output_path.exists() {
        return Err(format!("refusing to overwrite {}", output_path.display()));
    }

    let private_key = PrivateKey::<TestnetV0>::from_str(
        fs::read_to_string(&private_key_path)
            .map_err(|error| {
                format!(
                    "read private key file {}: {error}",
                    private_key_path.display()
                )
            })?
            .trim(),
    )
    .map_err(|error| format!("parse Testnet private key: {error}"))?;
    let program = Program::<TestnetV0>::from_str(
        &fs::read_to_string(&program_path)
            .map_err(|error| format!("read program {}: {error}", program_path.display()))?,
    )
    .map_err(|error| format!("parse Aleo program {}: {error}", program_path.display()))?;
    let query = PublicTestnetQuery(
        RestQuery::<TestnetV0>::from_str(DEFAULT_TESTNET_ENDPOINT)
            .map_err(|error| format!("configure Testnet REST query: {error}"))?,
    );
    let store = ConsensusStore::<TestnetV0, ConsensusMemory<TestnetV0>>::open(0u16)
        .map_err(|error| format!("open ephemeral snarkVM storage: {error}"))?;
    let vm = VM::from(store).map_err(|error| format!("initialize snarkVM: {error}"))?;

    for dependency_path in dependencies {
        let dependency_path = PathBuf::from(dependency_path);
        let transaction = serde_json::from_str::<Transaction<TestnetV0>>(
            &fs::read_to_string(&dependency_path).map_err(|error| {
                format!(
                    "read dependency transaction {}: {error}",
                    dependency_path.display()
                )
            })?,
        )
        .map_err(|error| {
            format!(
                "parse dependency transaction {}: {error}",
                dependency_path.display()
            )
        })?;
        let deployment = transaction.deployment().ok_or_else(|| {
            format!(
                "dependency transaction {} is not a deployment",
                dependency_path.display()
            )
        })?;
        vm.process()
            .load_deployment(deployment)
            .map_err(|error| format!("load dependency {}: {error}", dependency_path.display()))?;
    }

    let mut rng = rng();
    let transaction = vm
        .deploy(&private_key, &program, None, 0, Some(&query), &mut rng)
        .map_err(|error| format!("synthesize deployment: {error}"))?;
    let Transaction::Deploy(_, deployment_id, owner, deployment, _) = transaction else {
        return Err("snarkVM did not return a deployment transaction".into());
    };
    let fee_authorization = vm
        .authorize_fee_public(&private_key, base_fee, 0, deployment_id, &mut rng)
        .map_err(|error| format!("authorize explicit public fee: {error}"))?;
    let fee = vm
        .execute_fee_authorization(fee_authorization, Some(&query), &mut rng)
        .map_err(|error| format!("prove explicit public fee: {error}"))?;
    let transaction = Transaction::from_deployment(owner, *deployment, fee)
        .map_err(|error| format!("assemble deployment transaction: {error}"))?;

    let encoded = serde_json::to_vec_pretty(&transaction)
        .map_err(|error| format!("encode deployment transaction: {error}"))?;
    fs::write(&output_path, encoded).map_err(|error| {
        format!(
            "write deployment transaction {}: {error}",
            output_path.display()
        )
    })?;

    let program_id = program.id();
    println!("program={program_id}");
    println!("transaction_id={}", transaction.id());
    println!("base_fee_microcredits={base_fee}");
    println!("transaction={}", output_path.display());
    Ok(())
}
