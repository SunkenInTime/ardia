#[cfg(debug_assertions)]
#[global_allocator]
static ALLOCATIONS: profile::strict::CountingAlloc = profile::strict::CountingAlloc;

fn main() {
    app::enter_pty_if_requested();
    app::enter_content_rules_if_requested();
    let code = app::run(std::env::args_os());
    app::logging::flush();
    std::process::exit(code);
}
