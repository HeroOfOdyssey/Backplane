# Backplane change register

Based on [upstream main at af4265bde0](https://github.com/BackplaneWorks/Backplane/commit/af4265bde0a24770daa27600729e5632dc37844d). The fork’s main branch mirrors upstream. Each review branch contains one proposal on that base. The combined branch integrates them for testing. Only submit individual review branches after approval.

## Active proposals

| ID | Change | Branch and diff | Commit | Upstream issue |
|---|---|---|---|---|
| IOS-01 | Isolate composer actions to mitigate Debug launch stack overflow | [review/launch](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/launch) | [db14793b7a](https://github.com/HeroOfOdyssey/Backplane/commit/db14793b7ab2ddd8967f02a9218da97ea0ad3c12) | [#2412](https://github.com/BackplaneWorks/Backplane/issues/2412) |
| IOS-02 | Retain a bounded history window with valid paging cursors | [review/history-cache](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/history-cache) | [ea4bc3168f](https://github.com/HeroOfOdyssey/Backplane/commit/ea4bc3168f356bfa78bbed1706642c2affd86426) | [#2432](https://github.com/BackplaneWorks/Backplane/issues/2432) |
| IOS-03 | Fill an initially short conversation | [review/fill-viewport](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/fill-viewport) | [76f9ad81ce](https://github.com/HeroOfOdyssey/Backplane/commit/76f9ad81cefbd01d2ad205a1821e130bf7ed7988) | [#2425](https://github.com/BackplaneWorks/Backplane/issues/2425) |
| IOS-04 | Page at the top edge during a scroll | [review/scroll-history](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/scroll-history) | [0793601425](https://github.com/HeroOfOdyssey/Backplane/commit/0793601425cdcdf5af6036560578797e607ee91e) | [#2427](https://github.com/BackplaneWorks/Backplane/issues/2427) |
| IOS-05 | Avoid a second scroll to a stale row on message count changes | [review/reading-position](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/reading-position) | [8f1dce8edd](https://github.com/HeroOfOdyssey/Backplane/commit/8f1dce8eddf9d007ede06b369724d606fcd59cd9) | [#2428](https://github.com/BackplaneWorks/Backplane/issues/2428) |
| IOS-06 | Jump to the latest message above the composer | [review/jump-latest](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/jump-latest) | [1530123b91](https://github.com/HeroOfOdyssey/Backplane/commit/1530123b91beafddce023171e5cd46917477b1ad) | [#2426](https://github.com/BackplaneWorks/Backplane/issues/2426) |
| IOS-10 | Keep vertical flicks out of swipe-to-reply | [review/swipe](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/swipe) | [43c43aad19](https://github.com/HeroOfOdyssey/Backplane/commit/43c43aad197ce3aca9575a44b9bb41b0ef36da60) | [#2421](https://github.com/BackplaneWorks/Backplane/issues/2421) |
| IOS-11 | Cancel pending jumps and clear reply highlights on dismissal | [review/reply](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/reply) | [46343bbcdd](https://github.com/HeroOfOdyssey/Backplane/commit/46343bbcdda2cc3c982015668bce298455f7d090) | [#2424](https://github.com/BackplaneWorks/Backplane/issues/2424) |
| IOS-12 | Make Background Work a full-width disclosure | [review/disclosure](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/disclosure) | [0472bd569e](https://github.com/HeroOfOdyssey/Backplane/commit/0472bd569e866e1e737691c540b7647637964000) | [#2430](https://github.com/BackplaneWorks/Backplane/issues/2430) |
| IOS-13 | Resolve sandbox links through the existing hub file rules | [review/sandbox-links](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/sandbox-links) | [332ddfdc76](https://github.com/HeroOfOdyssey/Backplane/commit/332ddfdc761301cf4f8de36c4a8f8f79d7261d9b) | [#2431](https://github.com/BackplaneWorks/Backplane/issues/2431) |
| IOS-14 | Preview self-contained HTML offline | [review/html-downloads](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/html-downloads) | [f1be9234b2](https://github.com/HeroOfOdyssey/Backplane/commit/f1be9234b24816b4a1993f1713893fb0d27d575a) | [#2433](https://github.com/BackplaneWorks/Backplane/issues/2433) |
| IOS-15 | Explain failed link taps | [review/link-errors](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/link-errors) | [cc6e394768](https://github.com/HeroOfOdyssey/Backplane/commit/cc6e394768112bd5054a6bf87deb7de9fbd9f5f6) | [#2423](https://github.com/BackplaneWorks/Backplane/issues/2423) |
| HUB-07 | Resolve linked inline images through the shared file policy | [review/inline-image-links](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/inline-image-links) | [e00dfd9212](https://github.com/HeroOfOdyssey/Backplane/commit/e00dfd92128ca5ff947cd2e37f0ba7c8f5951513) | [#2434](https://github.com/BackplaneWorks/Backplane/issues/2434) |
| HUB-08 | Allow 32 MiB inline images over binary downloads | [review/inline-image-size](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/inline-image-size) | [bab7ab59bc](https://github.com/HeroOfOdyssey/Backplane/commit/bab7ab59bc34c5297ab680987f9b890249229ec0) | Pending |
| HUB-01 | Allow opt-in command deadlines | [review/ipc-timeouts](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/ipc-timeouts) | [30ca3de726](https://github.com/HeroOfOdyssey/Backplane/commit/30ca3de72646082c58270d4efe7ba0c70bf34e87) | [#2429](https://github.com/BackplaneWorks/Backplane/issues/2429) |
| HUB-02 | Flag ambiguous headless write timeouts | [review/ipc-outcomes](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/ipc-outcomes) | [bf6299fd41](https://github.com/HeroOfOdyssey/Backplane/commit/bf6299fd41c68a93cfebabb3e3b0769e81eed53b) | [#2422](https://github.com/BackplaneWorks/Backplane/issues/2422) |
| HUB-03 | Reserve time for board commit, refill and save | [review/board-finalization](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/board-finalization) | [9c07dcd5ca](https://github.com/HeroOfOdyssey/Backplane/commit/9c07dcd5caaea7a6282ec10846443d6e95cb0ee8) | [#2422](https://github.com/BackplaneWorks/Backplane/issues/2422) |
| HUB-04 | Keep applied results when refill or save fails | [review/committed-outcomes](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/committed-outcomes) | [c3a865d032](https://github.com/HeroOfOdyssey/Backplane/commit/c3a865d0322d64237d0e55362bd31b33a6ba22ea) | [#2422](https://github.com/BackplaneWorks/Backplane/issues/2422) |
| HUB-05 | Correlate opt-in operation, router and IPC timings | [review/edit-timings](https://github.com/HeroOfOdyssey/Backplane/compare/main...review/edit-timings) | [e2413d066e](https://github.com/HeroOfOdyssey/Backplane/commit/e2413d066efcea0a504610a447d45108e44054ea) | [#2429](https://github.com/BackplaneWorks/Backplane/issues/2429) |

## Upstream decisions

- **IOS-01** The paired-device Debug build at [e359d3d235](https://github.com/HeroOfOdyssey/Backplane/commit/e359d3d23569e96d7fb4fc515709c0b81d92162e) still exhausted the main-thread stack in DataThreadView.composer after the [upstream thread refactor](https://github.com/BackplaneWorks/Backplane/commit/d2aa8999d3aa75cccda8672343f29d9414a5e2aa). Keep the upstream thread structure and isolate only the composer action row. See [issue 2412](https://github.com/BackplaneWorks/Backplane/issues/2412). Release behavior remains unverified.
- **IOS-05, IOS-07 through IOS-09** Keep [upstream prepend anchoring](https://github.com/BackplaneWorks/Backplane/pull/1945) and native follow behavior. Retire the custom offset tracker, pan observer and momentum overrides. IOS-05 now only limits stale restoration on count changes.
- **HUB-03** Keep [upstream cooperative routing](https://github.com/BackplaneWorks/Backplane/pull/2167). The additional router cutoff has been removed.
- **HUB-06** Withdrawn. Project output conventions stay outside Backplane. No fallback copies, custom agent instructions or permission changes.

## Verification by proposal

- **IOS-01** Cold-launch the paired Debug build with a thread open. Check composer controls and attachments. The prior mitigated build relaunched successfully after rollback. Retest the integrated version separately.
- **IOS-02** Reopen a paged conversation. Check the 128-entry cap, deduplication and ability to reach older messages.
- **IOS-03** On iOS 18+, open folded history. Stop once scrollable, exhausted or a request fails.
- **IOS-04** On iOS 18+, drag to the top. Request at most one page per gesture. Keep the manual control available.
- **IOS-05** Read older messages while a reply arrives. Verify upstream’s first-row handler remains responsible for prepends.
- **IOS-06** With the keyboard visible and hidden, tap the arrow while away from the end. The action uses the upstream scroll proxy and follow state.
- **IOS-10** Alternate vertical flicks with horizontal replies. Check short and fast drags on device.
- **IOS-11** Dismiss a reply before its target loads. Check search and reply focus independently.
- **IOS-12** Tap the title, empty space and chevron. Check VoiceOver and the 44-point minimum height.
- **IOS-13** Check encoded paths, anchors, missing files and denied destinations. No alternate storage path.
- **IOS-14** Check the isolated viewer on downloaded reports up to 8 MB and project reports from 200 KB to 8 MB. Small project documents retain the editor.
- **IOS-15** Check missing, unavailable and refused links. Dismiss the alert and open a valid link.
- **HUB-01** Leave defaults intact. Check ordinary and heavy overrides between 30 and 180 seconds, including invalid values.
- **HUB-02** Delay a write reply. Verify the warning directs the caller to check state before retrying.
- **HUB-03** Keep the upstream route budget algorithm. Board writes reserve a quarter of the total, capped at 60 seconds. Verify reads remain unaffected.
- **HUB-04** After commit, delay refill. Check for an unconfirmed refill and no save attempt. Check late save separately.
- **HUB-05** Enable BACKPLANE_KICAD_TIMINGS=1 and check durations without payloads. Nested measurements overlap.

- **HUB-07** Send an absolute link to a shared project image in an assistant reply. Check the image on the phone, refuse unshared destinations and verify the original snapshot after retargeting the link. The v0.17.1 backport is on [hub/inline-image-links](https://github.com/HeroOfOdyssey/Backplane/tree/hub/inline-image-links).

- **HUB-08** Fetch a 32 MiB snapshot via message.image with metaOnly and compare the authenticated download with the original. Refuse one byte over. Legacy base64, upload and generic file limits stay unchanged. See the [v0.17.1 backport](https://github.com/HeroOfOdyssey/Backplane/tree/hub/inline-image-size).

## Integration notes

The integrated build combines the history modifiers in the thread view and applies the IPC outcome handling with the configured deadline. The board edit combines timed commands and phase budgets with explicit outcomes. Refresh each proposal against upstream before submission.
