//! Per-command KiCad deadlines. Keep the stock policy unless explicitly extended.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Policy {
    pub ordinary: u64,
    pub heavy: u64,
}

impl Policy {
    pub fn current() -> Self {
        use std::env::var;
        Self::parse(
            var("BACKPLANE_KICAD_IPC_TIMEOUT_SECS").ok().as_deref(),
            var("BACKPLANE_KICAD_HEAVY_TIMEOUT_SECS").ok().as_deref(),
        )
    }

    fn parse(normal: Option<&str>, heavy: Option<&str>) -> Self {
        let seconds = |s: Option<&str>| s.and_then(|v| v.parse::<u64>().ok()).filter(|n| (30..=180).contains(n));
        let ordinary = seconds(normal).unwrap_or(30);
        Self { ordinary, heavy: seconds(heavy).unwrap_or(ordinary).max(ordinary) }
    }

    pub fn request(&self, ty: &str) -> u64 {
        match ty.rsplit('.').next().unwrap_or(ty) {
            "BeginCommit" => 15,
            "Ping" => 30,
            name if heavy_command(name) => self.heavy,
            _ => self.ordinary,
        }
    }
}

pub fn heavy_command(name: &str) -> bool {
    matches!(name, "SketchRoute" | "CreateItems" | "UpdateItems" | "DeleteItems" |
        "EndCommit" | "RefillZones" | "SaveDocument" | "GetItems" | "GetItemsByNet" | "GetConnectedItems")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_and_invalid_values() {
        for pair in [(None, None), (Some("0"), Some("181")), (Some("bad"), Some("-1"))] {
            assert_eq!(Policy::parse(pair.0, pair.1), Policy { ordinary: 30, heavy: 30 });
        }
    }
    #[test]
    fn independent_budgets() {
        let p = Policy::parse(Some("60"), Some("180"));
        assert_eq!(p.request("common.BeginCommit"), 15);
        assert_eq!(p.request("Ping"), 30);
        assert_eq!(p.request("GetDocument"), 60);
        for ty in ["board.SketchRoute", "UpdateItems", "EndCommit", "SaveDocument"] {
            assert_eq!(p.request(ty), 180);
        }
        assert_eq!(Policy::parse(Some("60"), Some("30")).heavy, 60);
    }
}
