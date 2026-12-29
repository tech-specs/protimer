use hardout_core::{Layout, Theme};
use hardout_server::output::{File, Looks, OutputSource};
use std::sync::Arc;

/// Stands in for the app: a page, one script, one SVG logo.
pub struct FakeOutput;

pub fn fake_output() -> Arc<dyn OutputSource> {
    Arc::new(FakeOutput)
}

fn file(bytes: &str, mime: &str) -> Option<File> {
    Some(File {
        bytes: bytes.into(),
        mime: mime.into(),
    })
}

impl OutputSource for FakeOutput {
    fn ui_file(&self, path: &str) -> Option<File> {
        assert!(!path.contains(".."), "asked for {path}");
        match path {
            "output.html" => file("<title>HardOut Output</title>", "text/html"),
            "assets/output-B_1-x.js" => file("run()", "text/javascript"),
            _ => None,
        }
    }

    fn show_image(&self, id: &str) -> Option<File> {
        (id == "logo-main").then(|| file("<svg/>", "image/svg+xml"))?
    }

    fn looks(&self) -> Looks {
        Looks {
            theme: Theme::default(),
            layouts: Layout::builtins(),
        }
    }
}
