//! Subcommands for building.
//!
//! Currently has the following functions:
//!
//! - [`build`]: Builds general cargo projects (i.e. tessera components) with `cargo build`
use crate::{flags, WorkspaceMember};
use anyhow::Context;
use std::path::Path;
use xshell::{cmd, Shell};

/// Build members of the tessera workspace.
///
/// Build behavior is controlled by the [`flags`](flags::Build). Calls some variation of `cargo
/// build` under the hood.
pub fn build(sh: &Shell, flags: flags::Build) -> anyhow::Result<()> {
    let _pd = sh.push_dir(crate::project_root());

    let cargo = crate::cargo()?;
    if flags.no_plugins && flags.plugins_only {
        eprintln!("Cannot use both '--no-plugins' and '--plugins-only'");
        std::process::exit(1);
    }

    // zellij-utils requires protobuf definition files to be present. Usually these are
    // auto-generated with `build.rs`-files, but this is currently broken for us.
    // See [this PR][1] for details.
    //
    // [1]: https://github.com/zellij-org/zellij/pull/2711#issuecomment-1695015818
    run_proto_codegen(sh, false);

    // Native component crates are linked into the application and Cargo tracks their sources.
    if flags.plugins_only {
        let mut command = cmd!(sh, "{cargo} build");
        for member in crate::workspace_members()
            .iter()
            .filter(|m| m.build && m.crate_name.contains("plugins"))
        {
            command = command.args(["-p", member.crate_name.rsplit('/').next().unwrap()]);
        }
        if flags.release {
            command = command.arg("--release");
        }
        return command
            .args(&flags.args)
            .run()
            .context("failed to build native components");
    }

    // Build non-plugin crates (native target).
    if !flags.plugins_only {
        for WorkspaceMember { crate_name, .. } in crate::workspace_members()
            .iter()
            .filter(|member| member.build && !member.crate_name.contains("plugins"))
        {
            let err_context = || format!("failed to build '{crate_name}'");

            let _pd = sh.push_dir(Path::new(crate_name));
            println!();
            let msg = format!(">> Building '{crate_name}'");
            crate::status(&msg);
            println!("{}", msg);

            let mut base_cmd = cmd!(sh, "{cargo} build");
            if flags.release {
                base_cmd = base_cmd.arg("--release");
            } else {
                base_cmd = base_cmd.args(["--profile", "dev-opt"]);
            }

            base_cmd = base_cmd.args(&flags.args);
            base_cmd.run().with_context(err_context)?;
        }
    }

    Ok(())
}

pub fn proto(sh: &Shell) -> anyhow::Result<()> {
    let msg = ">> Generating protobuffer code";
    crate::status(msg);
    println!("{}", msg);

    run_proto_codegen(sh, true);
    Ok(())
}

pub fn manpage(sh: &Shell) -> anyhow::Result<()> {
    let msg = ">> Generating man pages";
    crate::status(msg);
    println!("{}", msg);

    let out_dir = crate::target_dir().join("man");
    let cargo = crate::cargo()?;
    let _pd = sh.push_dir(crate::project_root());
    cmd!(
        sh,
        "{cargo} run --quiet --no-default-features -- setup --generate-man-pages {out_dir}"
    )
    .run()
    .context("failed to generate man pages")?;
    println!("Man pages written to {}", out_dir.display());
    Ok(())
}

fn run_proto_codegen(sh: &Shell, force: bool) {
    let zellij_utils_basedir = crate::project_root().join("zellij-utils");
    let _pd = sh.push_dir(&zellij_utils_basedir);

    for (out_subdir, src_subdir, include_file) in crate::protobuf_codegen::PROTOBUF_SETS {
        let out_dir = sh.current_dir().join(out_subdir);
        let src_dir = sh.current_dir().join(src_subdir);
        std::fs::create_dir_all(&out_dir).unwrap();

        let last_generated = out_dir
            .join(include_file)
            .metadata()
            .and_then(|m| m.modified());
        let mut needs_regeneration = force;

        for entry_path in crate::protobuf_codegen::proto_files(&src_dir).unwrap() {
            let modified = entry_path.metadata().and_then(|m| m.modified());
            needs_regeneration |= match (&last_generated, modified) {
                (Ok(last_generated), Ok(modified)) => modified > *last_generated,
                _ => true,
            };
        }

        if needs_regeneration {
            crate::protobuf_codegen::generate(&src_dir, &out_dir, include_file).unwrap();
        }
    }
}
