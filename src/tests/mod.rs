//! Shared fixtures for crate-level tests.
mod activation;
mod capture;
mod deployment;
mod desktop;
mod migration;
mod packages;

use crate::{common::*, install::*, snapshot};
use std::{
    cell::Cell,
    fs,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

fn fixture() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    mkdir(&dir.path().join(".config/hypr/user_configs")).unwrap();
    let p = dir.path().join(".config/hypr/user_configs/monitors.lua");
    fs::write(&p, "home=@@DOTFILES_HOME@@\n").unwrap();
    let link = dir.path().join(".config/selected");
    symlink("hypr/user_configs/monitors.lua", &link).unwrap();
    write_json(
        &dir.path().join("snapshot.json"),
        &Manifest {
            format: 1,
            files: vec![
                Entry::from_file(dir.path(), &p).unwrap(),
                Entry::from_file(dir.path(), &link).unwrap(),
            ],
        },
    )
    .unwrap();
    dir
}

#[derive(Default)]
struct Fake {
    installed: Cell<bool>,
    commands: Vec<(String, Vec<String>, Option<PathBuf>)>,
    fail_build: bool,
    root: bool,
}
impl System for Fake {
    fn which(&self, _: &str) -> bool {
        self.installed.get()
    }
    fn is_arch(&self) -> bool {
        true
    }
    fn is_root(&self) -> Result<bool> {
        Ok(self.root)
    }
    fn run(&mut self, cmd: &str, args: &[String], cwd: Option<&Path>) -> Result<()> {
        self.commands
            .push((cmd.into(), args.to_vec(), cwd.map(Path::to_owned)));
        if cmd == "makepkg" {
            if self.fail_build {
                return fail("build failed");
            }
            self.installed.set(true);
        }
        if cmd == "git"
            && args
                .iter()
                .any(|a| a == "https://github.com/ohmyzsh/ohmyzsh.git")
        {
            let checkout = Path::new(args.last().unwrap());
            mkdir(checkout)?;
            fs::write(checkout.join("oh-my-zsh.sh"), "# fixture")?;
            if self.fail_build {
                return fail("clone failed");
            }
        }
        Ok(())
    }
}
