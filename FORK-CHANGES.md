# Backplane change register

[The fork’s main branch](https://github.com/HeroOfOdyssey/Backplane/tree/main) contains our customizations. The December 21 sync starts at [BackplaneWorks main](https://github.com/BackplaneWorks/Backplane/commit/b25d653ed177773ffa354bd727b68f56671b9385) and adds [ten commits](https://github.com/HeroOfOdyssey/Backplane/compare/b25d653ed177773ffa354bd727b68f56671b9385...29b31093bffcb45095eb4f33b2ea482c334d13b2). The [previous build](https://github.com/HeroOfOdyssey/Backplane/tree/archive/combined-d2309a693) remains available for rollback.

## Active changes

| ID | Change | Commits |
|---|---|---|
| HUB-08 | 32 MiB inline images via authenticated blob downloads | [`3c2cb1828`](https://github.com/HeroOfOdyssey/Backplane/commit/3c2cb1828beb84e794b0614ffde85a1748ead9d1) |
| HUB-05 | Per-operation KiCad timing correlation | [`a1bcd5766`](https://github.com/HeroOfOdyssey/Backplane/commit/a1bcd5766c611c10a126ce53d4c8b421c4302e71) |
| MOBILE-01 | Keyboard dismissal and accidental Stop protection | [`2ec4691dc`](https://github.com/HeroOfOdyssey/Backplane/commit/2ec4691dc1c6d963bcb86a6c7e89a55d02c3e830) |
| MOBILE-02 | Release iOS keyboard focus when entering or leaving the viewer | [`d98e84602`](https://github.com/HeroOfOdyssey/Backplane/commit/d98e84602e16054a4e0c2b0ed486804ad91f9d82) |
| HUB-09 | [Provider opt-out](https://github.com/BackplaneWorks/Backplane/issues/2682) and persistent settings | [`d5195d1c4`](https://github.com/HeroOfOdyssey/Backplane/commit/d5195d1c48c699d696ce6cd55133eb86210aa752), [`a44b669b6`](https://github.com/HeroOfOdyssey/Backplane/commit/a44b669b651578a32f144a348bcf5e944f9fc8e4) |
| HUB-10 | Codex CLI login status for custom providers | [`3e2fc94c8`](https://github.com/HeroOfOdyssey/Backplane/commit/3e2fc94c8935483815c697aa2d8e1f5796441c6e) |
| STREAM-01 | Adaptive editor and browser streaming | [`7b4a783ae`](https://github.com/HeroOfOdyssey/Backplane/commit/7b4a783ae4a090bcad1b57a5bdff8588769c93df) |
| PCB-01 | [Saved PCB color profiles](https://github.com/BackplaneWorks/Backplane/issues/2699) with Midnight as the fork default | [`53b914d06`](https://github.com/HeroOfOdyssey/Backplane/commit/53b914d063fb733f661ce6308c31b0a191623907), [`29b31093b`](https://github.com/HeroOfOdyssey/Backplane/commit/29b31093bffcb45095eb4f33b2ea482c334d13b2) |

## Upstream decisions

- Use upstream’s [mobile renderer](https://github.com/BackplaneWorks/Backplane/issues/2683), [board selection](https://github.com/BackplaneWorks/Backplane/issues/2684) and [Claude probe fixes](https://github.com/BackplaneWorks/Backplane/issues/2681).
- Use the upstream composer, scrolling, swipe, reply cancellation, history cache, Background Work disclosure, file links, isolated HTML preview and photo viewer. Keep the upstream attachment queue on both phones.
- Use upstream image resolution, deadlines, post-commit results and stage timings. HUB-05 adds per-call logging under BACKPLANE_KICAD_TIMINGS=1. It records no arguments or replies.
- HUB-08 retains the legacy base64 response limit and ordinary blob limit. Verify a 32 MiB linked snapshot byte for byte, reject one extra byte and refuse targets outside allowed roots.
- Check that sending a draft dismisses the keyboard, a second tap cannot immediately interrupt the turn and Stop works after 300 ms.

[Earlier change register](https://github.com/HeroOfOdyssey/Backplane/blob/1df6fa561ab89f565925df6554da0245056de293/FORK-CHANGES.md)
