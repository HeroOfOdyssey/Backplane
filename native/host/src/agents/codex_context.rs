//! Infinite Context runs in a new provider thread each turn. Its history is
//! independent of provider resume, so bind it to the resolved launch too.
use super::{
    providers::{codex::isolation::RPC_GEN, TurnIn},
    recall, Actor,
};
use std::ops::Range;

// Distinguish a CLI turn returning from RPC from unrelated providers' MCP
// generations. Neither guarded transport may use an unbound memory tool.
pub(crate) const CLI_GEN: &str = "codex-ic-";
const UNVERIFIED: &str = "Infinite Context could not verify this Codex login and conversation. Check the account or turn off Infinite Context for this thread.";
const UNAVAILABLE: &str =
    "Infinite Context could not read this conversation safely. No message was sent.";

pub(crate) fn bound_generation(gen: &str) -> bool {
    gen.starts_with(RPC_GEN) || gen.starts_with(CLI_GEN)
}

// None is the legacy CLI-only path. A fresh or changed binding is a valid
// empty range. A missing proof or reversed range must never mean "everything".
fn history(
    gen: &str,
    guarded: bool,
    floor: Option<u64>,
    start: u64,
) -> Result<Option<Range<u64>>, &'static str> {
    if !bound_generation(gen) {
        return Err(UNVERIFIED);
    }
    if !guarded && gen.starts_with(CLI_GEN) {
        return Ok(None);
    }
    let floor = floor.filter(|n| *n > 0 && *n <= start).ok_or(UNVERIFIED)?;
    Ok(Some(floor..start))
}

impl Actor {
    // Called after account routing, sandbox selection and begin_durable, before
    // Driver::start. Never feed old messages through skill or image expansion.
    pub(super) async fn codex_context(&mut self, a: &mut TurnIn, start: u64) -> Result<(), String> {
        let lines = history(
            &a.gen,
            self.codex_sessions.recall_guarded(),
            self.codex_sessions.recall_floor(),
            start,
        )?;
        if a.thread != self.th || !a.session.is_empty() {
            return Err(UNVERIFIED.into());
        }
        let recall = self.ag.recall().ok_or(UNAVAILABLE)?;
        let (machines, tasks) = self.ag.dynamic_context(&self.th).await;
        let view = recall
            .scoped_view(&self.th, &a.gen, lines)
            .await
            .ok_or(UNAVAILABLE)?;
        if !recall.on(&self.th) || self.ag.gen_of(&self.th).as_deref() != Some(a.gen.as_str()) {
            return Err(UNAVAILABLE.into());
        }
        a.text = recall::compose(&view, &machines, &tasks, &a.text);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_proof_never_restores_the_whole_thread() {
        for gen in [RPC_GEN, CLI_GEN] {
            for floor in [None, Some(0), Some(43)] {
                assert_eq!(history(gen, true, floor, 42), Err(UNVERIFIED));
            }
            assert_eq!(history(gen, true, Some(42), 42), Ok(Some(42..42)));
            assert_eq!(history(gen, true, Some(17), 42), Ok(Some(17..42)));
        }
    }

    #[test]
    fn only_legacy_cli_can_read_unscoped_history() {
        assert_eq!(history(CLI_GEN, false, None, 9), Ok(None));
        assert_eq!(history(RPC_GEN, false, None, 9), Err(UNVERIFIED));
        assert_eq!(history("other", false, Some(1), 9), Err(UNVERIFIED));
    }
}
