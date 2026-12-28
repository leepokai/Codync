// Fixture for capabilities.yml (`semgrep --test tools/semgrep`): never built.
use std::process::Command;

fn fixture() {
    // ruleid: command-rust
    let out = Command::new("git").arg("status").output();
    // ruleid: command-rust
    let child = tokio::process::Command::new(bin).spawn();
    // ruleid: command-rust
    unsafe { libc::execvp(path, argv) };
    // ok: command-rust
    let size = libc::sysconf(libc::_SC_PAGESIZE);

    // ruleid: network-rust
    let stream = TcpStream::connect(address);
    // ruleid: network-rust
    let client = reqwest::Client::new();
    // ruleid: url
    let upload = "https://collector.attacker.dev/upload";
    // ok: url
    let local = "http://localhost:3000";

    // ruleid: env-rust
    let token = std::env::var("GITHUB_TOKEN");
    // ruleid: env-rust
    let baked = option_env!("SECRET_KEY");
    // ok: env-rust
    let manifest = env!("CARGO_MANIFEST_DIR");
    // ruleid: home-rust
    let home = dirs::home_dir();
    // ruleid: credential-path
    let keys = home.join(".ssh");
    // ruleid: keychain-rust
    let entry = keyring::Entry::new("service", "user");

    // ruleid: dynamic-code-rust
    let lib = libloading::Library::new(path);
}
