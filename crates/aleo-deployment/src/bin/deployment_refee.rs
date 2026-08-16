//! Replace the public fee of a saved Testnet deployment transaction.
//!
//! This is intentionally narrow: it preserves the deployment, program owner,
//! verifying keys and program checksum byte-for-byte, and proves only a new
//! `credits.aleo/fee_public` transition with a higher explicit base fee.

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

const DEFAULT_TESTNET_ENDPOINT: &str = "https://api.explorer.provable.com/v1";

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
        template_path,
        private_key_path,
        base_fee,
        output_path,
        priority_fee @ ..,
    ] = args.as_slice()
    else {
        return Err(
            "usage: deployment_refee <saved-deployment.json> <private-key-file> <base-fee-microcredits> <new-output-transaction.json> [priority-fee-microcredits]".into(),
        );
    };
    let priority_fee = match priority_fee {
        [] => 0,
        [priority_fee] => priority_fee
            .to_string_lossy()
            .parse::<u64>()
            .map_err(|error| format!("priority fee must be a u64: {error}"))?,
        _ => {
            return Err(
                "usage: deployment_refee <saved-deployment.json> <private-key-file> <base-fee-microcredits> <new-output-transaction.json> [priority-fee-microcredits]".into(),
            );
        }
    };
    let template_path = PathBuf::from(template_path);
    let private_key_path = PathBuf::from(private_key_path);
    let output_path = PathBuf::from(output_path);
    let base_fee = base_fee
        .to_string_lossy()
        .parse::<u64>()
        .map_err(|error| format!("base fee must be a u64: {error}"))?;
    if base_fee == 0 {
        return Err("base fee must be nonzero".into());
    }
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
    let template = serde_json::from_str::<Transaction<TestnetV0>>(
        &fs::read_to_string(&template_path).map_err(|error| {
            format!("read saved deployment {}: {error}", template_path.display())
        })?,
    )
    .map_err(|error| {
        format!(
            "parse saved deployment {}: {error}",
            template_path.display()
        )
    })?;
    let Transaction::Deploy(_, deployment_id, owner, deployment, _) = template else {
        return Err(format!(
            "{} is not a deployment transaction",
            template_path.display()
        ));
    };
    let program_id = deployment.program().id().to_string();

    let query = PublicTestnetQuery(
        RestQuery::<TestnetV0>::from_str(DEFAULT_TESTNET_ENDPOINT)
            .map_err(|error| format!("configure Testnet REST query: {error}"))?,
    );
    let store = ConsensusStore::<TestnetV0, ConsensusMemory<TestnetV0>>::open(0u16)
        .map_err(|error| format!("open ephemeral snarkVM storage: {error}"))?;
    let vm = VM::from(store).map_err(|error| format!("initialize snarkVM: {error}"))?;
    let mut rng = rng();
    let authorization = vm
        .authorize_fee_public(
            &private_key,
            base_fee,
            priority_fee,
            deployment_id,
            &mut rng,
        )
        .map_err(|error| format!("authorize explicit public fee: {error}"))?;
    let fee = vm
        .execute_fee_authorization(authorization, Some(&query), &mut rng)
        .map_err(|error| format!("prove explicit public fee: {error}"))?;
    let transaction = Transaction::from_deployment(owner, *deployment, fee)
        .map_err(|error| format!("assemble deployment transaction: {error}"))?;

    fs::write(
        &output_path,
        serde_json::to_vec_pretty(&transaction)
            .map_err(|error| format!("encode deployment transaction: {error}"))?,
    )
    .map_err(|error| {
        format!(
            "write deployment transaction {}: {error}",
            output_path.display()
        )
    })?;
    println!("program={program_id}");
    println!("transaction_id={}", transaction.id());
    println!("base_fee_microcredits={base_fee}");
    println!("priority_fee_microcredits={priority_fee}");
    println!("transaction={}", output_path.display());
    Ok(())
}
