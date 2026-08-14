use std::{fs, path::PathBuf, process::ExitCode};

#[cfg(feature = "keygen-fixtures")]
use std::{fs::OpenOptions, io::Write, path::Path};

use aleo_coordinator::ProvingPayload;
#[cfg(feature = "keygen-fixtures")]
use aleo_prover::canonical_keygen_payloads;
use aleo_prover::generate_keys_from_payloads;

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
    if let [command, output_dir] = args.as_slice()
        && command == "fixtures"
    {
        #[cfg(feature = "keygen-fixtures")]
        return write_canonical_fixtures(PathBuf::from(output_dir));
        #[cfg(not(feature = "keygen-fixtures"))]
        {
            let _ = output_dir;
            return Err(
                "the fixtures command requires: cargo run -p aleo-prover --features keygen-fixtures --bin native_key_tool -- fixtures <new-payload-directory>"
                    .into(),
            );
        }
    }
    let [command, output_dir, payload_files @ ..] = args.as_slice() else {
        return Err(usage());
    };
    if command != "generate" || payload_files.is_empty() {
        return Err(usage());
    }
    let mut payloads = Vec::with_capacity(payload_files.len());
    for path in payload_files {
        let path = PathBuf::from(path);
        let bytes = fs::read(&path)
            .map_err(|error| format!("read proving payload {}: {error}", path.display()))?;
        payloads.push(
            ProvingPayload::decode(&bytes)
                .map_err(|error| format!("decode proving payload {}: {error}", path.display()))?,
        );
    }
    let reports = generate_keys_from_payloads(payloads.iter(), PathBuf::from(output_dir))
        .map_err(|error| error.to_string())?;
    for report in reports {
        println!(
            "relation={:?} pk={} vk={}",
            report.relation,
            report.parent_proving_key.display(),
            report.parent_verifying_key.display()
        );
        if let (Some(pk), Some(vk)) = (report.overlay_proving_key, report.overlay_verifying_key) {
            println!("overlay_pk={} overlay_vk={}", pk.display(), vk.display());
        }
    }
    Ok(())
}

#[cfg(feature = "keygen-fixtures")]
fn write_canonical_fixtures(output_dir: PathBuf) -> Result<(), String> {
    fs::create_dir(&output_dir).map_err(|error| {
        format!(
            "create new payload fixture directory {}: {error}",
            output_dir.display()
        )
    })?;
    let payloads = canonical_keygen_payloads().map_err(|error| error.to_string())?;
    for payload in payloads {
        let stem = aleo_deployment::relation_specs()
            .iter()
            .find(|spec| spec.relation == payload.relation)
            .ok_or_else(|| format!("missing deployment spec for {:?}", payload.relation))?
            .artifact_stem;
        let path = output_dir.join(format!("{stem}.payload.borsh"));
        write_new(&path, &payload.encode().map_err(|error| error.to_string())?)?;
        println!("relation={:?} payload={}", payload.relation, path.display());
    }
    FileSync::sync_directory(&output_dir)?;
    Ok(())
}

#[cfg(feature = "keygen-fixtures")]
fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create new payload {}: {error}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("persist payload {}: {error}", path.display()))
}

#[cfg(feature = "keygen-fixtures")]
struct FileSync;

#[cfg(feature = "keygen-fixtures")]
impl FileSync {
    fn sync_directory(path: &Path) -> Result<(), String> {
        fs::File::open(path)
            .and_then(|directory| directory.sync_all())
            .map_err(|error| format!("sync payload directory {}: {error}", path.display()))
    }
}

fn usage() -> String {
    "usage:\n  native_key_tool fixtures <new-payload-directory>\n  native_key_tool generate <new-key-directory> <payload.borsh>..."
        .into()
}
