use std::process::Command;

fn run(program: &str, args: &[&str]) -> Result<(), Box<dyn std::error::Error>> {
    let status = Command::new(program).args(args).status()?;
    if !status.success() {
        return Err(format!("{program} failed ({status})").into());
    }
    Ok(())
}

pub fn main(apply: bool) -> Result<(), Box<dyn std::error::Error>> {
    println!("Development tools: docker docker-compose docker-buildx, NVM 0.41.0, Bun, Zed");
    if !apply {
        println!("Preview only. Add --apply to install.");
        return Ok(());
    }
    let uid = Command::new("id").arg("-u").output()?;
    if String::from_utf8(uid.stdout)?.trim() == "0" {
        return Err("Run as your normal user; sudo is used for pacman.".into());
    }
    run(
        "sudo",
        &[
            "pacman",
            "-Syu",
            "--needed",
            "docker",
            "docker-compose",
            "docker-buildx",
        ],
    )?;
    run(
        "bash",
        &[
            "-c",
            "curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash",
        ],
    )?;
    run("bash", &["-c", "curl -fsSL https://bun.sh/install | bash"])?;
    run("sh", &["-c", "curl -f https://zed.dev/install.sh | sh"])?;
    println!("Setup complete. Restart your shell to load NVM and Bun.");
    Ok(())
}
