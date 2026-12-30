//! A Codex launch can read just the log interval proven by its last successful
//! binding. The normal tree uses thread-wide positional IDs and the compactor
//! batches unrelated spans. Never take even a singleton summary from it. Build
//! a local view with the archive index and the existing extractive compactor.
use super::{compact, name_len, tree, Kept, Leaf, Part, Reader, Recall, Weak, HIGH};
use crate::agents::codex_context::{bound_generation, CLI_GEN};
use std::ops::Range;

pub(super) struct Binding {
    generation: String,
    // None is explicitly authorized only for CLI-only threads.
    lines: Option<Range<u64>>,
}

impl Recall {
    pub(super) async fn bind_codex(
        &self,
        thread: &str,
        gen: &str,
        lines: Option<Range<u64>>,
    ) -> Option<String> {
        if !bound_generation(gen) || !self.on(thread) {
            return None;
        }
        let agents = self.hub.agents.get()?.upgrade()?;
        let view = match &lines {
            Some(range)
                if range.start > 0
                    && range.start <= range.end
                    && range.end <= self.hub.store.len() as u64 + 1 =>
            {
                self.scoped_block(thread, range.clone()).await?
            }
            None if gen.starts_with(CLI_GEN) => self.view(thread).await,
            _ => return None,
        };
        if agents.gen_of(thread).as_deref() != Some(gen) || !self.on(thread) {
            return None;
        }
        self.codex.lock().unwrap().insert(
            thread.to_owned(),
            Binding {
                generation: gen.to_owned(),
                lines,
            },
        );
        self.kick();
        Some(view)
    }

    pub(super) fn codex_scope(
        &self,
        thread: &str,
        gen: &str,
    ) -> Result<Option<Range<u64>>, &'static str> {
        const UNBOUND: &str = "Memory is unavailable for this Codex turn.";
        let current = self
            .hub
            .agents
            .get()
            .and_then(Weak::upgrade)
            .and_then(|ag| ag.gen_of(thread));
        if !bound_generation(gen) {
            return if current.as_deref().is_some_and(bound_generation) {
                Err(UNBOUND)
            } else {
                Ok(None)
            };
        }
        let bindings = self.codex.lock().unwrap();
        let binding = bindings.get(thread).ok_or(UNBOUND)?;
        if current.as_deref() != Some(gen) || binding.generation != gen {
            return Err(UNBOUND);
        }
        Ok(binding.lines.clone())
    }

    pub(super) async fn scoped_leaves(&self, thread: &str, lines: Range<u64>) -> Vec<Leaf> {
        if lines.is_empty() {
            return Vec::new();
        }
        let mut leaves = self.leaves(thread).await;
        // Pending restart checks may insert older log pointers. Test each
        // source, not just the first and last indices of a positional range.
        // A steer can be refused or unconfirmed after MessagePosted. Do not
        // replay it on the next turn through an independent memory channel.
        leaves.retain(|leaf| {
            lines.contains(&u64::from(leaf.seq))
                && (leaf.who == 1 || (leaf.who == 0 && leaf.turn_start))
        });
        leaves
    }

    pub(super) async fn scoped_block(&self, thread: &str, lines: Range<u64>) -> Option<String> {
        let mut leaves = self.scoped_leaves(thread, lines).await;
        // The turn carries pending mail and the current question in full.
        while leaves.last().is_some_and(|l| matches!(l.who, 0 | 3)) {
            leaves.pop();
        }
        if leaves.is_empty() {
            return Some(String::new());
        }
        let (store, cache) = (self.hub.store.clone(), self.leaf_texts.clone());
        tokio::task::spawn_blocking(move || {
            let kept = Kept::default();
            let lens = Default::default();
            let mut reader = Reader::with_caches(&store, &kept, &leaves, &lens, None, Some(&cache));
            let size = |p: Part| {
                // Upper bounds let the planner choose spans before hydration.
                name_len(p) + 2 + if p.0 == 0 { tree::NODE } else { tree::MERGED }
            };
            let (parts, _) = tree::fit(&[], leaves.len() as u64, &size, &|_| true, HIGH);
            reader.extract_scoped(&parts).then_some(())?;
            let rows = parts
                .iter()
                .map(|&p| tree::line(p, &reader.shown(p)))
                .collect::<Vec<_>>();
            Some(tree::block(&rows, HIGH))
        })
        .await
        .ok()?
    }
}

impl Reader<'_> {
    // Hydrate in bounded pages. Fold each completed pair immediately and
    // release both child strings. Zoom repeats the same fold on a subrange.
    pub(super) fn extract_scoped(&mut self, parts: &[Part]) -> bool {
        debug_assert!(self.kept.nodes.is_empty());
        for &part in parts {
            let (first, last) = tree::span(part);
            for start in (first..=last).step_by(128) {
                let page = (start..=last.min(start + 127))
                    .map(|id| (0, id))
                    .collect::<Vec<_>>();
                self.preload_messages(&page);
                for mut node in page {
                    let Some(said) = self.said(node.1) else {
                        return false;
                    };
                    let leaf = if self.fits(node.1) {
                        said
                    } else {
                        self.source(node)
                            .and_then(|source| compact::extract(node, &source))
                            .unwrap_or_else(|| tree::clip(&said))
                    };
                    self.draft.insert(node, leaf);
                    while node != part && node.1 % 2 == 1 {
                        node = tree::parent(node);
                        let Some(source) = self.source(node) else {
                            return false;
                        };
                        let summary = compact::extract(node, &source).unwrap_or_else(|| {
                            // A rare validation miss (e.g. punctuation-only
                            // messages) still needs a dated, zoomable parent.
                            let (a, b) = source.split_once('\n').unwrap_or((&source, ""));
                            format!("[…] {} · {}", tree::cut(a, 300), tree::cut(b, 300))
                        });
                        self.draft.insert(node, summary);
                        for child in tree::halves(node) {
                            self.draft.remove(&child);
                        }
                    }
                }
                self.parsed_msgs.borrow_mut().clear();
            }
        }
        true
    }
}
