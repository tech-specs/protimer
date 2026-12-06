//! Import diff preview: what an imported rundown would change, before the
//! operator commits it. Segments are matched by title (case-insensitive,
//! first unmatched occurrence), since imported segments carry fresh ids.

use protimer_core::{Rundown, Segment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiffEntry {
    Added {
        title: String,
    },
    Removed {
        title: String,
    },
    Changed {
        title: String,
        fields: Vec<&'static str>,
    },
    Unchanged {
        title: String,
    },
}

fn changed_fields(a: &Segment, b: &Segment) -> Vec<&'static str> {
    let mut f = Vec::new();
    if a.planned != b.planned {
        f.push("duration");
    }
    if a.presenter != b.presenter {
        f.push("presenter");
    }
    if a.notes != b.notes {
        f.push("notes");
    }
    if a.scheduled_start != b.scheduled_start {
        f.push("start");
    }
    if a.anchor != b.anchor {
        f.push("anchor");
    }
    f
}

/// Compare the current rundown to an incoming one, in incoming order, with
/// removed segments listed last.
pub fn diff_rundowns(current: &Rundown, incoming: &Rundown) -> Vec<DiffEntry> {
    let mut used = vec![false; current.segments.len()];
    let mut out = Vec::new();
    for new in &incoming.segments {
        let key = new.title.to_lowercase();
        let hit = current
            .segments
            .iter()
            .enumerate()
            .position(|(i, old)| !used[i] && old.title.to_lowercase() == key);
        match hit {
            Some(i) => {
                used[i] = true;
                let fields = changed_fields(&current.segments[i], new);
                let title = new.title.clone();
                out.push(if fields.is_empty() {
                    DiffEntry::Unchanged { title }
                } else {
                    DiffEntry::Changed { title, fields }
                });
            }
            None => out.push(DiffEntry::Added {
                title: new.title.clone(),
            }),
        }
    }
    for (i, old) in current.segments.iter().enumerate() {
        if !used[i] {
            out.push(DiffEntry::Removed {
                title: old.title.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn reports_added_removed_changed() {
        let m = |t: &str, s: u64| Segment::new(t, Duration::from_secs(s));
        let cur = Rundown {
            segments: vec![m("Doors", 600), m("Keynote", 1800), m("Panel", 900)],
        };
        let inc = Rundown {
            segments: vec![m("doors", 600), m("Keynote", 2400), m("Lunch", 3600)],
        };
        let d = diff_rundowns(&cur, &inc);
        assert_eq!(
            d,
            vec![
                DiffEntry::Unchanged {
                    title: "doors".into()
                },
                DiffEntry::Changed {
                    title: "Keynote".into(),
                    fields: vec!["duration"]
                },
                DiffEntry::Added {
                    title: "Lunch".into()
                },
                DiffEntry::Removed {
                    title: "Panel".into()
                },
            ]
        );
    }
}
