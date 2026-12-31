mod assets;
mod code;
mod code_runs;
mod comments;
mod design_system;
mod disconnect;
mod export;
mod external;
mod file_moves;
mod fonts;
mod guidance;
mod journal;
mod lens;
mod libraries;
mod lint;
mod live;
mod local_golden;
mod portable;
mod research;
mod restore_screen;
mod server;
mod sessions;
mod skills;
#[path = "../support/mod.rs"]
mod support;
mod thumbs;
mod unload;
mod versions;
mod workspace;

/// Copy an entire disposable test folder, including the hidden project state.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}
