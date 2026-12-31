//! Decode only visible thumbnails. The live client uses a bounded worker queue.
//! One-shot rendering has no event loop and resolves previews synchronously.
use crate::{Execution, storage::Source};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{self, Receiver, SyncSender},
    },
};

fn decode(source: &Source, path: &Path) -> Option<Arc<str>> {
    let bytes = source.read(path, 16 * 1024 * 1024).ok()?;
    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let image = if image.width().max(image.height()) > 400 {
        image.thumbnail(400, 400)
    } else {
        image
    };
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(
        format!(
            "data:image/png;base64,{}",
            STANDARD.encode(out.into_inner())
        )
        .into(),
    )
}

type Request = (u64, PathBuf);
struct Worker {
    send: SyncSender<Request>,
    recv: Receiver<(Request, Option<Arc<str>>)>,
}
pub struct Previews {
    execution: Execution<Worker>,
    generation: u64,
    cache: HashMap<PathBuf, Option<Arc<str>>>,
    pending: std::collections::HashSet<PathBuf>,
}
impl Previews {
    pub fn invalidate(&mut self) {
        // A completed job can still be in flight when the same path is
        // reloaded. Never accept its result into the new directory snapshot.
        self.generation += 1;
        self.cache.clear();
        self.pending.clear();
    }
    fn new(execution: Execution<Worker>) -> Self {
        Self {
            execution,
            generation: 0,
            cache: HashMap::new(),
            pending: Default::default(),
        }
    }

    pub fn inline(source: Source) -> Self {
        Self::new(Execution::Inline(source))
    }

    pub fn background(source: Source, redraw: impl Fn() + Send + 'static) -> Self {
        let (send, jobs) = mpsc::sync_channel::<Request>(16);
        let (results, recv) = mpsc::channel();
        std::thread::spawn(move || {
            for (generation, path) in jobs {
                let thumb = decode(&source, &path);
                if results.send(((generation, path), thumb)).is_err() {
                    break;
                }
                redraw()
            }
        });
        Self::new(Execution::Background(Worker { send, recv }))
    }
    pub fn prepare(&mut self, visible: &[&Path]) {
        self.cache.retain(|k, _| visible.contains(&k.as_path()));
        if let Execution::Background(worker) = &self.execution {
            for ((generation, path), thumb) in worker.recv.try_iter() {
                if generation != self.generation {
                    continue;
                }
                self.pending.remove(&path);
                if visible.contains(&path.as_path()) {
                    self.cache.insert(path, thumb);
                }
            }
        }
        for &path in visible {
            if self.cache.contains_key(path) || self.pending.contains(path) {
                continue;
            }
            match &self.execution {
                Execution::Background(worker) => {
                    if worker.send.try_send((self.generation, path.into())).is_ok() {
                        self.pending.insert(path.into());
                    }
                }
                Execution::Inline(source) => {
                    self.cache.insert(path.into(), decode(source, path));
                }
            }
        }
    }

    pub fn get(&self, path: &Path) -> Option<&Arc<str>> {
        self.cache.get(path)?.as_ref()
    }
}
