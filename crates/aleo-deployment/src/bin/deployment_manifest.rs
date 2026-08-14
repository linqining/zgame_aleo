use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

use aleo_deployment::AleoDeploymentManifest;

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
    let [keys_dir, output, mode @ ..] = args.as_slice() else {
        return Err(
            "usage: deployment_manifest <authenticated-key-directory> <new-manifest-path> [product|all]".into(),
        );
    };
    let keys_dir = PathBuf::from(keys_dir);
    let output = PathBuf::from(output);
    let manifest = match mode {
        [] => AleoDeploymentManifest::from_product_key_directory(&keys_dir),
        [value] if value == "product" => {
            AleoDeploymentManifest::from_product_key_directory(&keys_dir)
        }
        [value] if value == "all" => AleoDeploymentManifest::from_key_directory(&keys_dir),
        _ => {
            return Err(
                "usage: deployment_manifest <authenticated-key-directory> <new-manifest-path> [product|all]".into(),
            );
        }
    }
    .map_err(|error| error.to_string())?;
    let bytes = manifest.encode().map_err(|error| error.to_string())?;
    let digest = manifest
        .artifact_digest()
        .map_err(|error| error.to_string())?;
    write_new(&output, &bytes)?;
    println!("manifest={}", output.display());
    println!("artifact_digest={}", hex::encode(digest));
    Ok(())
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|error| format!("create manifest directory {}: {error}", parent.display()))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create new manifest {}: {error}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("persist manifest {}: {error}", path.display()))
}
