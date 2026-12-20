# Backplane change register

[main](https://github.com/BackplaneWorks/Backplane/commit/52767ac0d5325b21d4c40781151b3d0a1c35969e) follows BackplaneWorks. [combined](https://github.com/HeroOfOdyssey/Backplane/commit/fee4f0df4ce2c6acfa615f9aad26b0551e574b02) keeps three changes on top. Each comparison below starts at the same upstream commit and contains one proposal.

## Active proposals

| ID | Change | Review | Commit |
|---|---|---|---|
| HUB-08 | Allow 32 MiB inline images over authenticated binary downloads | [review/inline-image-size-52767](https://github.com/HeroOfOdyssey/Backplane/compare/52767ac0d5325b21d4c40781151b3d0a1c35969e...review/inline-image-size-52767) | [73549b3514](https://github.com/HeroOfOdyssey/Backplane/commit/73549b3514e149f083fbb4f02d109fca48013b29) |
| HUB-05 | Correlate KiCad IPC, router and operation durations across overlapping edits | [review/edit-timings-52767](https://github.com/HeroOfOdyssey/Backplane/compare/52767ac0d5325b21d4c40781151b3d0a1c35969e...review/edit-timings-52767) | [833d64bc2b](https://github.com/HeroOfOdyssey/Backplane/commit/833d64bc2b8901e4ad4a408fdb61b83f36c584e7) |
| MOBILE-01 | Dismiss the iOS keyboard on send and guard against accidental Stop taps for 300 ms on both platforms | [review/phone-send-52767](https://github.com/HeroOfOdyssey/Backplane/compare/52767ac0d5325b21d4c40781151b3d0a1c35969e...review/phone-send-52767) | [aa3b916246](https://github.com/HeroOfOdyssey/Backplane/commit/aa3b916246638f9db9d7f251bdcbce2e5fabebc3) |

## Upstream decisions

- Use the upstream composer, scrolling, swipe, reply cancellation, history cache, Background Work disclosure, file links, isolated HTML preview and photo viewer. Keep the upstream attachment queue on both phones.
- Use upstream image resolution, deadlines, post-commit results and stage timings. HUB-05 adds per-call logging under BACKPLANE_KICAD_TIMINGS=1. It records no arguments or replies.
- HUB-08 retains the legacy base64 response limit and ordinary blob limit. Verify a 32 MiB linked snapshot byte for byte, reject one extra byte and refuse targets outside allowed roots.
- Check that sending a draft dismisses the keyboard, a second tap cannot immediately interrupt the turn and Stop works after 300 ms.

The [previous register](https://github.com/HeroOfOdyssey/Backplane/blob/af8c5c8433ba489ad08892976f9ff3537b5f741e/FORK-CHANGES.md) preserves issue links, withdrawn approaches and the earlier verification notes. The [previous combined branch](https://github.com/HeroOfOdyssey/Backplane/commit/dbd0df39b7d74dd97d716e66bc39415c33d3b074) also carried [photo zoom](https://github.com/HeroOfOdyssey/Backplane/commit/52bf4be29b6a992abb00b507de47fce4066232bf) and [phone send](https://github.com/HeroOfOdyssey/Backplane/commit/405401bc6f402bfc1b695da65bc62e9fafec5ea9). [Upstream photo zoom](https://github.com/BackplaneWorks/Backplane/commit/465793bb4bdd78608784c82ee32653c11c313364) now covers both platforms.
