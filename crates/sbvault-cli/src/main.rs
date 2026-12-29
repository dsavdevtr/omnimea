#[global_allocator]
static WIPE: sbvault::WipeOnFree = sbvault::WipeOnFree;

fn main() -> std::process::ExitCode {
    sbvault_cli::entry()
}
