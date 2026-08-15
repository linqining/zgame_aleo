use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

use aleo_deployment::{AleoDeploymentManifest, ManifestRelation};
use aleo_finality::Digest;
use borsh::BorshDeserialize;

#[allow(dead_code)]
#[derive(BorshDeserialize)]
struct V9Manifest {
    schema_version: u16,
    network: String,
    state_program: String,
    state_program_digest: Digest,
    betting_program: String,
    betting_program_digest: Digest,
    betting_raise_program: String,
    betting_raise_program_digest: Digest,
    betting_bet_program: String,
    betting_bet_program_digest: Digest,
    betting_reveal_program: String,
    betting_reveal_program_digest: Digest,
    round_check_program: String,
    round_check_program_digest: Digest,
    round_call_program: String,
    round_call_program_digest: Digest,
    round_fold_program: String,
    round_fold_program_digest: Digest,
    settlement_program: String,
    settlement_program_digest: Digest,
    relations: Vec<ManifestRelation>,
}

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
    let [input, output] = args.as_slice() else {
        return Err("usage: deployment_manifest_rebind_v7 <v9-manifest> <new-v10-manifest>".into());
    };
    let input = PathBuf::from(input);
    let output = PathBuf::from(output);
    let bytes = fs::read(&input)
        .map_err(|error| format!("read legacy manifest {}: {error}", input.display()))?;
    let legacy = V9Manifest::deserialize(&mut bytes.as_slice())
        .map_err(|error| format!("decode legacy v9 manifest: {error}"))?;
    if legacy.schema_version != 9 {
        return Err(format!("expected schema v9, got {}", legacy.schema_version));
    }
    let manifest = AleoDeploymentManifest::rebind_authenticated_relations(legacy.relations)
        .map_err(|error| error.to_string())?;
    let encoded = manifest.encode().map_err(|error| error.to_string())?;
    write_new(&output, &encoded)?;
    println!("manifest={}", output.display());
    println!(
        "artifact_digest={}",
        hex::encode(
            manifest
                .artifact_digest()
                .map_err(|error| error.to_string())?
        )
    );
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create v10 manifest {}: {error}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("persist v10 manifest {}: {error}", path.display()))
}
