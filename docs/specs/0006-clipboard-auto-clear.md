## Problem Statement

Racktui sudah punya aksi copy untuk password Host dan Key, tetapi clipboard belum teruji dan belum punya jaminan pembersihan otomatis. Pengguna bisa meninggalkan password Host atau private Key di clipboard tanpa batas waktu, padahal clipboard bisa dibaca aplikasi lain atau malware. Di sisi lain, copy juga harus benar-benar bekerja di Wayland, X11, terminal yang mendukung OSC 52, maupun sesi remote/headless; saat ini implementasi hanya menulis OSC 52 dan fallback `wl-copy`/`xclip` yang belum tervalidasi.

## Solution

Semua copy dari Racktui melewati satu layanan clipboard yang mencoba beberapa backend clipboard yang tersedia (native Wayland/X11 dan OSC 52 terminal), melaporkan berhasil/gagal dengan jujur, dan menjadwalkan pembersihan otomatis tepat 2 menit setelah copy terakhir. Copy ulang mengganti isi dan mereset hitungan 2 menit. Lock atau keluar aplikasi tetap membersihkan clipboard segera. Setelah 2 menit, clipboard dibersihkan tanpa perlu aksi pengguna, dan status bar memberi tahu hasilnya.

## User Stories

1. As a Racktui user, I want copying a Host password to work from the Hosts view so that I can paste it into another application without memorizing it.
2. As a Racktui user, I want copying a Key public key to work so that I can paste it into server configuration or a Git host.
3. As a Racktui user, I want copying a Key private key to work so that I can move it into another tool when needed.
4. As a Racktui user, I want any value copied by Racktui to be cleared from the clipboard automatically 2 minutes after the last copy so that secrets do not linger indefinitely.
5. As a Racktui user, I want the countdown to start from the most recent copy so that copying again resets my full 2-minute window.
6. As a Racktui user, I want the clipboard to stay usable for the full 2 minutes and only clear at/after the deadline so that the timer does not remove content prematurely.
7. As a Racktui user, I want a copy action to work on Wayland when `wl-copy`/`wl-clipboard` is available so that clipboard works in a native Wayland session.
8. As a Racktui user, I want a copy action to work on X11 when `xclip` or `xsel` is available so that clipboard works in a native X11 session.
9. As a Racktui user, I want OSC 52 to be used as the terminal fallback so that clipboard can work over SSH or where no native clipboard tool is installed and the terminal supports OSC 52.
10. As a Racktui user, I want Racktui to try all available usable backends when copying so that a terminal that ignores OSC 52 still gets clipboard content via native tooling, and vice versa.
11. As a Racktui user, I want a clear error status when every clipboard backend fails so that I do not believe a secret was copied when it was not.
12. As a Racktui user, I want no auto-clear timer scheduled when copy fails so that a later unrelated clipboard action is not mistakenly cleared.
13. As a Racktui user, I want the status bar to say the value was copied and that it clears in 2 minutes so that the security behavior is visible.
14. As a Racktui user, I want the status bar to report when the clipboard was cleared automatically so that I know the secret is gone.
15. As a Racktui user, I want locking the Vault to clear the clipboard immediately, regardless of remaining time, so that locking protects copied secrets right away.
16. As a Racktui user, I want quitting Racktui normally to clear the clipboard immediately so that closing the app does not leave secrets behind.
17. As a Racktui user, I want clearing to be safe when no Racktui copy is active or when the clipboard was already cleared so that lock/quit and timer expiry cannot error visibly or hang.
18. As a Racktui user, I want clearing to target every backend that accepted the last Racktui copy so that no backend retains the secret while another is cleared.
19. As a Racktui user, I want copying a new value to replace the previous value and deadline atomically so that rapid successive copies cannot leave an older secret in one backend.
20. As a Racktui user, I want clipboard content from Racktui not to be retained inside the app after copy (only backend handles/deadline) so that the secret is not duplicated in app state.
21. As a security-conscious user, I want the app never to log or display the clipboard payload in status/error messages so that copied secrets do not leak through UI or logs.
22. As a user on a headless or remote terminal, I want copy to degrade cleanly (try OSC 52, report failure if unavailable) without crashing or blocking the event loop so that SSH use remains responsive.
23. As a user whose terminal is slow or whose native clipboard command hangs, I want clipboard operations bounded/non-blocking for the TUI event loop so that copying or clearing cannot freeze keyboard input.
24. As a Racktui user, I want the clear operation after 2 minutes to happen automatically while I am still in the UI or a terminal tab so that I do not have to remember to clear it manually.
25. As a Racktui user, I want auto-clear to work independently of auto-lock timing so that changing auto-lock config does not weaken the 2-minute clipboard guarantee.
26. As a Racktui user, I want existing copy shortcuts/action buttons for Host and Key to use the same clipboard lifecycle so that behavior is consistent across modules.
27. As a Racktui user, I want public key copies to use the same 2-minute rule so that the rule is simple and predictable even for non-secret text.
28. As a Racktui user, I want the clipboard lifecycle to survive switching between Hosts, Keys, Tunnels, and Transfer views so that changing module does not cancel the pending clear.
29. As a Racktui user, I want the clipboard lifecycle to survive opening/closing terminal tabs while unlocked so that my copy still clears on schedule.
30. As a Racktui user, I want the timer to stop and clear immediately when the Vault locks so that locked state never has an active pending clipboard secret.
31. As a tester/maintainer, I want clipboard backends and time injectable at a public seam so that expiry and fallback behavior can be tested deterministically without touching the real system clipboard.
32. As a tester/maintainer, I want tests to prove exactly 120 seconds (not 1 minute or 5 minutes) as the clear deadline so that the requirement cannot drift accidentally.
33. As a tester/maintainer, I want tests for backend failure combinations (native fails/OSC52 succeeds, native succeeds/OSC52 unavailable, all fail) so that fallback behavior is protected.
34. As a Debian/Linux user, I want clipboard support to add no mandatory runtime dependency beyond optional tool detection so that installing Racktui does not force a clipboard daemon/tool.
35. As a Debian/Linux user, I want OSC 52 output to remain a valid terminal escape sequence so that terminal rendering is not corrupted when copying.
36. As a developer, I want clipboard policy implemented in one module/service rather than scattered across views so that changing the 2-minute rule or backend order happens in one place.

## Implementation Decisions

- Introduce one clipboard service module as the single owner of copy/clear policy: it receives copy requests, chooses available backends, schedules a 120-second deadline from the last successful copy, and clears on expiry, lock, or quit. Views and key handlers never write clipboard escapes or spawn clipboard commands directly.
- Clipboard backends are a system-boundary abstraction with a small contract: probe availability, write text, clear, and report success/failure without blocking the UI event loop indefinitely. Backend process execution is time-bounded; a hung `wl-copy`/`xclip`/`xsel` must not freeze the TUI.
- Backend candidates on Linux:
  - Wayland native clipboard via `wl-copy` when a Wayland session is available, with clear via empty write/`--clear`.
  - X11 native clipboard via `xclip` or `xsel` when an X display is available, with clear via empty input/`--clear`.
  - OSC 52 terminal escape written to the terminal output, with clear via empty OSC 52 payload.
  All usable candidates are attempted for a copy (not first-success-only) so terminal fallback and native tooling cover each other; the service records which backends accepted the write. Clear is sent to every backend that accepted. Copy succeeds if at least one backend accepted; otherwise an error is surfaced and no deadline is armed.
- Clipboard content is written from the caller-supplied value and not retained in the service after the backend write; only active backend markers and the expiry timestamp remain. Status/error messages never include the copied text. Existing secret exposure/reveal behavior in the TUI is unchanged.
- Auto-clear deadline is a fixed 120 seconds from the most recent successful copy; it is independent of the auto-lock setting. Repeated copy replaces content and resets the deadline. The main loop's periodic tick (or an equivalent timer owned by the app) polls the service so expiry fires automatically while the app remains running, within one tick of the deadline.
- Lock and quit call the service's immediate clear (before dropping Vault data where applicable); the pending deadline is cancelled after clear. Clear is idempotent and safe with no active copy.
- Because OSC 52 is write-only and native clipboard ownership cannot be observed uniformly, expiry clear is unconditional while a Racktui copy is active; clearing replaces current clipboard content with empty content. This guarantees secret removal at the cost of possibly clearing another app's content copied inside the 2-minute window; documented as an explicit trade-off.
- Status feedback: successful copy sets a non-secret status message such as copied/clears in 2 minutes; auto-clear sets a concise cleared message; backend failure sets an error status without secret content. Status text uses terms Host, Key, Vault consistently with the glossary.
- Existing copy entry points (Host password, Key public key, Key private key) are rewired to the clipboard service and keep their existing shortcuts/action buttons. No new clipboard UX beyond the reported status and lifecycle is required.
- Clipboard backend tooling is optional at runtime; no hard dependency is added to the application or Debian package. The service detects tools/session availability at call time or caches availability per session without failing startup when they are missing.

## Testing Decisions

- A good test verifies observable clipboard policy through a public seam, not internal helper functions or real system clipboard state: given a copy and a controlled clock, the correct backend operations happen and clear happens at the deadline/lock/quit.
- One new seam is proposed: the public clipboard service interface with injected backend implementations and injected time. Backends are faked at the system boundary (recording writes/clears and simulating availability/failure/hang); tests do not depend on a real Wayland/X11 session or terminal OSC 52 support.
- Test cases to cover at this seam:
  - copy writes the text to every available backend and arms a deadline of 120 seconds;
  - content is not cleared before 120 seconds and is cleared exactly when the clock reaches 120 seconds;
  - repeated copy updates backends and resets the deadline to 120 seconds from the new copy;
  - lock/quit call immediate clear and cancel the pending deadline;
  - clear sends empty content to every backend that accepted the copy (including mixed native + OSC 52);
  - fallback combinations: native unavailable/OSC 52 accepted; native accepted/OSC 52 unavailable; all backends fail -> copy fails, no deadline armed, no later clear;
  - clear is idempotent with no active copy and after deadline expiry;
  - status/result metadata never contains the copied payload;
  - hung/failing backend returns failure/timeout without blocking the service's caller;
  - existing Host/Key copy actions trigger the service at their current UI seams (verified via existing app-level behavior or a thin integration boundary without rewriting UI tests).
- Prior art: existing integration specs for Vault, Storage, Domain, and SSH/SFTP/Tunnel boundary use public seams and injected/fake external boundaries; this seam follows the same pattern with a fake clipboard backend and deterministic clock instead of real OS clipboard.
- Optional manual/PTY smoke check with a real terminal supporting OSC 52 can validate the terminal path, but is not the only automated gate; automated tests must pass headless.

## Out of Scope

- Clipboard history, clipboard managers, or reading clipboard content back into Racktui.
- Copying arbitrary terminal buffer text, backup codes, or other new UI copy commands not already present (unless covered by existing Host/Key copy actions).
- Guaranteed clearing after process crash, `kill -9`, terminal crash, or app closed before a pending clear runs; OS clipboards cannot be cleared by a dead process.
- Syncing clipboard across devices, SSH remote clipboard forwarding, or image/binary clipboard content.
- Adding mandatory Wayland/X11 clipboard tool dependencies to the package or changing Debian packaging metadata.
- Encrypting clipboard contents at the OS level or preventing clipboard managers from storing history; managers that capture content before clear are outside Racktui's control.
- Changing auto-lock timeout behavior or Vault security architecture.

## Further Notes

- Existing behavior already calls clipboard helpers from Host/Key copy paths and clears on lock/quit; this spec replaces those scattered best-effort calls with one tested service and adds the 2-minute auto-clear contract.
- The 2-minute rule is a product security guarantee, not a configurable setting in this scope; if configurability is wanted later, add an explicit setting spec and test it separately.
- Clipboard secrets may temporarily live in terminal emulator/system clipboard storage or optional clipboard manager history even after clear; auto-clear only guarantees Racktui empties its own clipboard writes after 120 seconds.
- The proposed seam is the clipboard service plus injected backend/clock. No other new seam is required; existing Host/Key UI behavior can be checked through the existing app boundary or manual smoke.

## Test Mapping

All tests live in `tests/clipboard_spec.rs` at the `racktui::clipboard` public seam (plus the `App` boundary for Host/Key integration).

- `copy_writes_every_available_backend_and_arms_120s_deadline` — user stories 1–3, 7–10, 13, 32; all usable backends attempted, unavailable skipped, copy arms 120s deadline.
- `content_stays_until_120s_then_clears_at_exactly_120s` — user stories 4–6, 14, 24, 32; usable at 119s, clears at exactly 120s, idempotent expiry poll.
- `repeated_copy_updates_backends_clears_stale_ones_and_resets_deadline` — user stories 5, 19, 28; repeated copy resets deadline and clears backends that no longer accept the new value.
- `fallback_combinations_cover_native_and_osc52` — user stories 7–10, 22, 33; native unavailable/OSC 52 accepted and native accepted/OSC 52 unavailable.
- `all_backends_failing_returns_error_and_arms_no_deadline` — user stories 11, 12, 21; failure is non-secret and schedules no later clear.
- `clear_targets_only_backends_that_accepted_and_is_idempotent` — user stories 17, 18; clear only accepted backends, idempotent with no active copy.
- `both_native_and_osc52_are_cleared_at_deadline` — user stories 18, 24; mixed native + OSC 52 cleared at expiry.
- `failed_repeated_copy_clears_old_value_and_disarms_deadline` — user stories 12, 19; failed replacement clears old value and cancels timer.
- `hung_or_failing_backends_time_out_without_blocking_caller_or_arming_deadline`, `hung_backend_does_not_prevent_other_backend_from_accepting_copy` — user stories 22, 23; bounded timeout, late completion self-clears without leaking, remaining backend succeeds.
- `osc52_writes_valid_base64_escape_and_empty_clear_escape` — user stories 9, 35; `\x1b]52;c;<base64>\x07` write and `\x1b]52;c;\x07` clear format.
- `system_service_constructs_without_requiring_clipboard_tools` — user stories 34, optional runtime tool detection.
- `host_and_key_copy_shortcuts_use_clipboard_service_with_non_secret_status` — user stories 1–3, 13, 21, 26, 27; Host/Key copy shortcuts use service and show non-secret status.
- `app_tick_auto_clears_at_120s_across_module_switch_even_with_auto_lock_disabled` — user stories 14, 24, 25, 28, 36; tick auto-clear persists across module switches independent of auto-lock.
- `copy_failure_shows_non_secret_error_and_arms_no_deadline` — user stories 11, 12, 21; app status error hides payload and no timer armed.
- `lock_clears_clipboard_immediately_and_cancels_pending_deadline`, `quit_clears_clipboard_immediately_and_cancels_pending_deadline` — user stories 15–17, 30; immediate clear on lock/quit cancels deadline.
