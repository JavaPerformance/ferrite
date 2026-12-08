//! Gauges (games/gauges): Kit 2's first demo, four dials and an
//! artificial horizon at 50 fps. No generated assets (text uses the
//! ROM's font).

use crate::project::Project;

pub fn project() -> Project {
    Project::new(crate::games_dir().join("gauges"))
}
