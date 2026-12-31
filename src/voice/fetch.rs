//! Getting the files in the background.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::download::Progress;
use super::engine::{Engine, Pack};
use super::helper::Helper;
use super::store::Store;
use super::{News, download};
use crate::handwriting::threads::in_background;

/// How often to tell how far it is.
const STEP: Duration = Duration::from_millis(300);

/// A download that runs. Dropping it stops it; what came stays for the next.
pub struct Fetch {
    helper: Arc<Helper>,
}

impl Fetch {
    pub fn start(engine: &'static dyn Engine, languages: &[&str], tell: impl Fn(News) + Send + 'static) -> Fetch {
        let (helper, packs) = (Arc::new(Helper::default()), engine.packs(languages));
        let curl = helper.clone();
        in_background(move || {
            let mut told: Option<Instant> = None;
            let mut progress = |done, total| {
                if told.is_none_or(|at| at.elapsed() >= STEP) {
                    told = Some(Instant::now());
                    tell(News::Fetching { done, total });
                }
            };
            let get = |pack: &Pack, part: &Path, progress: Progress| download::get(&curl, pack.url, pack.size, part, progress);
            let fetched = Store::of(engine).fetch(&packs, &get, &mut progress);
            if !curl.is_stopped() {
                tell(News::Fetched(fetched));
            }
        });
        Fetch { helper }
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        self.helper.stop();
    }
}
