//! Resolve only the desktop icons needed by live applications, on the
//! collector thread. The separate Rust decoder exits after each new batch.
use crate::lists::Row;
use std::{
    collections::{BTreeSet, HashMap},
    sync::Arc,
};

pub const SIDE: usize = 40;
const BYTES: usize = 4 * SIDE * SIDE;
pub type Image = Arc<[u8]>;
#[derive(Default)]
pub struct Cache(HashMap<String, Option<Image>>);
impl Cache {
    pub fn assign(&mut self, rows: &mut [Row]) {
        let live: BTreeSet<_> = rows
            .iter()
            .map(|r| r.icon.as_str())
            .filter(|n| !n.is_empty() && *n != "mission-center-zero" && n.len() <= 4096)
            .collect();
        self.0.retain(|k, _| live.contains(k.as_str()));
        let new = live
            .into_iter()
            .filter(|n| !self.0.contains_key(*n))
            .collect::<Vec<_>>();
        for names in new.chunks(128) {
            let output = std::env::current_exe()
                .ok()
                .and_then(|path| {
                    std::process::Command::new(path.with_file_name("zero-icons"))
                        .arg(SIDE.to_string())
                        .args(names)
                        .output()
                        .ok()
                })
                .filter(|out| out.status.success() && out.stdout.len() == names.len() * BYTES);
            for (i, &name) in names.iter().enumerate() {
                let bitmap = output
                    .as_ref()
                    .map(|o| &o.stdout[i * BYTES..(i + 1) * BYTES])
                    .filter(|bytes| bytes.iter().any(|v| *v != 0))
                    .map(Image::from);
                self.0.insert(name.to_owned(), bitmap);
            }
        }
        for row in rows {
            row.bitmap = self.0.get(&row.icon).cloned().flatten();
        }
    }
}
