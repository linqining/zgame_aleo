use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

use aleo_deployment::{DEPLOYMENT_NETWORK, canonical_program_artifacts};

const LEO_VERSION: &str = "4.4.1";
const DEPLOY_HELPER_PROGRAM: &str = "zgame_deploy_helper_v1.aleo";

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
    let [output] = args.as_slice() else {
        return Err("usage: deployment_programs <new-output-directory>".into());
    };
    let output = PathBuf::from(output);
    let programs = canonical_program_artifacts().map_err(|error| error.to_string())?;
    fs::create_dir(&output).map_err(|error| {
        format!(
            "create new program bundle directory {}: {error}",
            output.display()
        )
    })?;
    fs::create_dir(output.join("src"))
        .map_err(|error| format!("create Leo source directory: {error}"))?;

    for program in &programs {
        write_new(&output.join(&program.program_id), program.source.as_bytes())?;
    }

    let mut manifest = format!(
        "schema=3\nsource_format=aleo-instructions\nnetwork={}\ndeployment_order={}\nleo_package=.\nleo_skip={}\n",
        DEPLOYMENT_NETWORK,
        programs.iter().map(|program| program.program_id.as_str()).collect::<Vec<_>>().join(","),
        DEPLOY_HELPER_PROGRAM,
    );
    for program in &programs {
        manifest.push_str(&format!("{}_digest={}\n", program.program_id, hex::encode(program.digest)));
    }
    write_new(&output.join("program-bundle.txt"), manifest.as_bytes())?;
    write_new(
        &output.join("program.json"),
        leo_package_manifest(&programs).as_bytes(),
    )?;
    write_new(
        &output.join("src/main.leo"),
        leo_deploy_helper_source().as_bytes(),
    )?;

    println!("program_bundle={}", output.display());
    for program in programs {
        println!(
            "program={} digest={}",
            program.program_id,
            hex::encode(program.digest)
        );
    }
    Ok(())
}

fn leo_package_manifest(programs: &[aleo_deployment::CanonicalProgramArtifact; 5]) -> String {
    let dependencies = programs
        .iter()
        .map(|program| {
            format!(
                "    {{\n      \"name\": \"{}\",\n      \"location\": \"local\",\n      \"path\": \"{}\",\n      \"edition\": null\n    }}",
                program.program_id, program.program_id
            )
        })
        .collect::<Vec<_>>()
        .join(",\n");
    format!(
        "{{\n  \"program\": \"{DEPLOY_HELPER_PROGRAM}\",\n  \"version\": \"0.1.0\",\n  \"description\": \"Deployment-only loader for canonical zgame_aleo AVM programs\",\n  \"license\": \"Apache-2.0\",\n  \"leo\": \"{LEO_VERSION}\",\n  \"dependencies\": [\n{dependencies}\n  ],\n  \"dev_dependencies\": null\n}}\n"
    )
}

fn leo_deploy_helper_source() -> String {
    format!(
        concat!(
            "// Deployment-only helper. Always pass `--skip zgame_deploy_helper_v1`.\n",
            "import zgame_poker_betting_core_v1.aleo;\n",
            "import zgame_poker_betting_amount_v1.aleo;\n",
            "import zgame_poker_round_v1.aleo;\n",
            "import zgame_poker_settlement_v1.aleo;\n\n",
            "program {} {{\n",
            "    @noupgrade\n",
            "    constructor() {{}}\n\n",
            "    fn deployment_probe() -> bool {{\n",
            "        return true;\n",
            "    }}\n",
            "}}\n"
        ),
        DEPLOY_HELPER_PROGRAM
    )
}

fn write_new(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|error| format!("create new artifact {}: {error}", path.display()))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| format!("persist artifact {}: {error}", path.display()))
}
