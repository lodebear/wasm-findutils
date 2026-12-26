// This file is part of the uutils findutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! The directory walk of find in the Lodebear sandbox (WASI Preview 2).
//!
//! walkdir needs file handles to follow links (`-L`) and device numbers to stay
//! on one file system (`-xdev`). It has neither on WASI and reports an error.
//! This walk follows each link to a directory with a new walkdir, and accepts
//! `-xdev` without effect.

use std::path::Path;

use walkdir::WalkDir;

use super::matchers::{Follow, WalkEntry, WalkError};
use super::Config;

pub struct Walk<'a> {
    config: &'a Config,
    follow: Follow,
    /// The walk of the starting point, then one for each link on the way to the
    /// current entry. The number is the depth at which the walk started.
    walks: Vec<(walkdir::IntoIter, usize)>,
}

impl<'a> Walk<'a> {
    pub fn new(root: &str, config: &'a Config) -> Self {
        // "link/" is the directory behind the link. The host ignores the slash.
        let follow = if config.follow == Follow::Never && root.ends_with('/') {
            Follow::Roots
        } else {
            config.follow
        };
        let mut walk = Self {
            config,
            follow,
            walks: vec![],
        };
        walk.start(Path::new(root), 0);
        walk
    }

    fn start(&mut self, path: &Path, depth: usize) {
        let mut walk = WalkDir::new(path)
            .contents_first(self.config.depth_first)
            .max_depth(self.config.max_depth - depth)
            .follow_root_links(self.follow != Follow::Never);
        if self.config.sorted_output {
            walk = walk.sort_by(|a, b| a.file_name().cmp(b.file_name()));
        }
        self.walks.push((walk.into_iter(), depth));
    }

    pub fn next(&mut self) -> Option<Result<WalkEntry, WalkError>> {
        loop {
            let (walk, start_depth) = self.walks.last_mut()?;
            let start_depth = *start_depth;
            let Some(result) = walk.next() else {
                self.walks.pop();
                continue;
            };
            let mut entry = match WalkEntry::from_walkdir(result, self.follow) {
                Ok(entry) => entry,
                Err(e) => return Some(Err(e)),
            };

            if self.follow == Follow::Always {
                let depth = start_depth + entry.depth();
                let is_new_link = entry.depth() > 0 && entry.path_is_symlink();
                let target = is_new_link.then(|| entry.path().metadata());
                let is_link_to_dir = matches!(&target, Some(Ok(target)) if target.is_dir());
                // Behind a link, a real directory can also be one of the parents.
                let is_dir_behind_link =
                    start_depth > 0 && entry.depth() > 0 && entry.file_type().is_dir();
                if (is_link_to_dir || is_dir_behind_link) && is_loop(entry.path(), depth) {
                    if is_dir_behind_link {
                        walk.skip_current_dir();
                    }
                    return Some(Err(WalkError::link_loop(entry.path(), depth)));
                }
                if is_link_to_dir {
                    self.start(entry.path(), depth);
                    continue;
                }
                if is_new_link || start_depth > 0 {
                    // A broken link stands for itself.
                    let follow = match target {
                        Some(Err(_)) => Follow::Never,
                        _ => Follow::Always,
                    };
                    entry = WalkEntry::new(entry.into_path(), depth, follow);
                }
            }

            if entry.depth() >= self.config.min_depth {
                return Some(Ok(entry));
            }
        }
    }

    pub fn skip_current_dir(&mut self) {
        if let Some((walk, _)) = self.walks.last_mut() {
            walk.skip_current_dir();
        }
    }
}

/// Whether a link at this depth leads back to a directory on its own path.
///
/// Compare paths: the host derives inode numbers from the path, so a link and
/// its target do not have the same number.
fn is_loop(link: &Path, depth: usize) -> bool {
    let Ok(target) = link.canonicalize() else {
        return false;
    };
    link.ancestors().skip(1).take(depth).any(|dir| {
        let dir = if dir.as_os_str().is_empty() {
            Path::new(".")
        } else {
            dir
        };
        dir.canonicalize().is_ok_and(|dir| dir == target)
    })
}
