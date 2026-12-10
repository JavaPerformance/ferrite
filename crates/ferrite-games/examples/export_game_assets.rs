//! Refresh the checked-in assets used by standalone Studio and zxc builds.
use std::{env, fs, io, path::Path};

use ferrite_games::{glimmerwood2, loworbit, rooms, tricks};

fn main() -> io::Result<()> {
    let project = match env::args().nth(1).as_deref() {
        Some("glimmerwood2") => glimmerwood2::project(),
        Some("loworbit") => loworbit::project(),
        Some("rooms") => rooms::project(),
        Some("tricks") => tricks::project(),
        _ => {
            return Err(io::Error::other(
                "Choose a project: glimmerwood2, loworbit, rooms or tricks",
            ));
        }
    };
    for (name, data) in project.generated {
        let path = Path::new(&name);
        if path.parent() != Some(Path::new("gen")) {
            return Err(io::Error::other(format!(
                "Unexpected generated path {name}"
            )));
        }
        let out = project.dir.join(path);
        if fs::read(&out).ok().as_deref() != Some(data.as_slice()) {
            fs::create_dir_all(project.dir.join("gen"))?;
            fs::write(&out, data)?;
            println!("{}", out.display());
        }
    }
    Ok(())
}
