use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

use aleo_deployment::{DEPLOYMENT_NETWORK, canonical_program_artifacts};

const LEO_VERSION: &str = "4.4.1";
const DEPLOY_HELPER_PROGRAM: &str = "zgame_deploy_helper_v1.aleo";
const ACTION_AUTH_WRAPPERS: [&str; 6] = [
    "zgame_poker_betting_core_v1.aleo",
    "zgame_poker_betting_raise_v1.aleo",
    "zgame_poker_betting_bet_v1.aleo",
    "zgame_poker_round_check_v1.aleo",
    "zgame_poker_round_call_v1.aleo",
    "zgame_poker_round_fold_v1.aleo",
];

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
    let (output, action_auth_only) = match args.as_slice() {
        [output] => (PathBuf::from(output), false),
        [output, flag] if flag == "--action-auth-wrappers" => (PathBuf::from(output), true),
        _ => {
            return Err(
                "usage: deployment_programs <new-output-directory> [--action-auth-wrappers]".into(),
            );
        }
    };
    let programs = canonical_program_artifacts().map_err(|error| error.to_string())?;
    let deployment_order = programs
        .iter()
        .filter(|program| {
            !action_auth_only || ACTION_AUTH_WRAPPERS.contains(&program.program_id.as_str())
        })
        .collect::<Vec<_>>();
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
        write_snarkos_package(&output, program, &programs)?;
    }

    let mut manifest = format!(
        "schema=3\nsource_format=aleo-instructions\nnetwork={}\ndeployment_order={}\nleo_package=.\nleo_skip={}\n",
        DEPLOYMENT_NETWORK,
        deployment_order
            .iter()
            .map(|program| program.program_id.as_str())
            .collect::<Vec<_>>()
            .join(","),
        DEPLOY_HELPER_PROGRAM,
    );
    for program in &programs {
        manifest.push_str(&format!(
            "{}_digest={}\n",
            program.program_id,
            hex::encode(program.digest)
        ));
    }
    write_new(&output.join("program-bundle.txt"), manifest.as_bytes())?;
    write_new(
        &output.join("program.json"),
        leo_package_manifest(&programs).as_bytes(),
    )?;
    write_new(
        &output.join("src/main.leo"),
        leo_deploy_helper_source(&programs).as_bytes(),
    )?;

    println!("program_bundle={}", output.display());
    println!(
        "deployment_scope={}",
        if action_auth_only {
            "action-auth-wrappers"
        } else {
            "full"
        }
    );
    for program in deployment_order {
        println!(
            "deploy_program={} digest={}",
            program.program_id,
            hex::encode(program.digest)
        );
    }
    Ok(())
}

fn leo_package_manifest(programs: &[aleo_deployment::CanonicalProgramArtifact; 15]) -> String {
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

fn write_snarkos_package(
    output: &Path,
    program: &aleo_deployment::CanonicalProgramArtifact,
    programs: &[aleo_deployment::CanonicalProgramArtifact; 15],
) -> Result<(), String> {
    let package = output.join("snarkos-packages").join(&program.program_id);
    fs::create_dir_all(package.join("imports")).map_err(|error| {
        format!(
            "create snarkos package directory {}: {error}",
            package.display()
        )
    })?;
    write_new(&package.join("main.aleo"), program.source.as_bytes())?;
    let state = programs
        .iter()
        .find(|candidate| candidate.program_id == "zgame_poker_state_v1.aleo")
        .ok_or_else(|| "canonical state program is missing".to_string())?;
    if program.program_id != state.program_id {
        write_new(
            &package.join("imports").join(&state.program_id),
            state.source.as_bytes(),
        )?;
    }
    write_new(
        &package.join("program.json"),
        snarkos_package_manifest(program, state).as_bytes(),
    )
}

fn snarkos_package_manifest(
    program: &aleo_deployment::CanonicalProgramArtifact,
    state: &aleo_deployment::CanonicalProgramArtifact,
) -> String {
    let dependencies = if program.program_id == state.program_id {
        "[]".to_string()
    } else {
        format!(
            "[\n    {{\n      \"name\": \"{}\",\n      \"location\": \"local\",\n      \"path\": \"imports/{}\",\n      \"edition\": null\n    }}\n  ]",
            state.program_id, state.program_id
        )
    };
    format!(
        "{{\n  \"program\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"description\": \"Single-program deployment package\",\n  \"license\": \"Apache-2.0\",\n  \"leo\": \"{LEO_VERSION}\",\n  \"dependencies\": {dependencies},\n  \"dev_dependencies\": null\n}}\n",
        program.program_id
    )
}

fn leo_deploy_helper_source(programs: &[aleo_deployment::CanonicalProgramArtifact; 15]) -> String {
    let imports = programs
        .iter()
        .filter(|program| program.program_id != "zgame_poker_state_v1.aleo")
        .map(|program| format!("import {};\n", program.program_id))
        .collect::<String>();
    format!(
        concat!(
            "// Deployment-only helper. Always pass `--skip zgame_deploy_helper_v1`.\n",
            "{}\n",
            "program {} {{\n",
            "    @noupgrade\n",
            "    constructor() {{}}\n\n",
            "    fn deployment_probe() -> bool {{\n",
            "        return true;\n",
            "    }}\n",
            "}}\n"
        ),
        imports, DEPLOY_HELPER_PROGRAM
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
