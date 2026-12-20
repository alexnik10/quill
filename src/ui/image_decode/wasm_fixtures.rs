//! Embedded showcase fixture bytes for the `wasm32` browser demo, which has
//! no local filesystem for reading `docs/screenshots/fixtures/`.
#![deny(clippy::indexing_slicing)]

use std::path::Path;

/// Returns embedded fixture bytes matching `path`'s filename, if bundled.
pub(super) fn lookup(path: &Path) -> Option<&'static [u8]> {
    let name = path.file_name()?.to_str()?;
    Some(match name {
        "av01.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av01.png"),
        "av02.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av02.png"),
        "av03.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av03.png"),
        "av04.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av04.png"),
        "av05.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av05.png"),
        "av06.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av06.png"),
        "av07.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av07.png"),
        "av08.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av08.png"),
        "av09.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av09.png"),
        "av10.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av10.png"),
        "av11.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av11.png"),
        "av12.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av12.png"),
        "av13.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av13.png"),
        "av14.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av14.png"),
        "av15.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av15.png"),
        "av16.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/av16.png"),
        "p1.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p1.jpg"),
        "p2.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p2.jpg"),
        "p3.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p3.jpg"),
        "p4.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p4.jpg"),
        "p5.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p5.jpg"),
        "p6.jpg" => include_bytes!("../../../docs/screenshots/fixtures/showcase/p6.jpg"),
        "cover1.png" => include_bytes!("../../../docs/screenshots/fixtures/showcase/cover1.png"),
        "demo-thumb.png" => include_bytes!("../../../docs/screenshots/fixtures/demo-thumb.png"),
        _ => return None,
    })
}
