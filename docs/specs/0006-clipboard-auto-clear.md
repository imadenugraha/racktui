## Problem Statement

Racktui sudah punya aksi copy untuk password Host dan Key, tetapi clipboard belum teruji dan belum punya jaminan pembersihan otomatis. Pengguna bisa meninggalkan password Host atau private Key di clipboard tanpa batas waktu, padahal clipboard bisa dibaca aplikasi lain atau malware. Di sisi lain, copy juga harus benar-benar bekerja di Wayland, X11, terminal yang mendukung OSC 52, maupun sesi remote/headless; saat ini implementasi hanya menulis OSC 52 dan fallback `wl-copy`/`xclip` yang belum tervalidasi.

## Solution

Semua copy dari Racktui melewati satu layanan clipboard non-blocking yang mencoba beberapa backend clipboard yang tersedia (native Wayland/X11 dan OSC 52 terminal), melaporkan berhasil/gagal dengan jujur lewat event yang dipoll pada tick aplikasi, dan menjadwalkan pembersihan otomatis tepat 2 menit setelah copy terakhir dimulai. Copy ulang mengganti isi dan mereset hitungan 2 menit. Lock atau keluar aplikasi tetap membersihkan clipboard segera tanpa membekukan UI. Setelah 2 menit, clipboard dibersihkan tanpa perlu aksi pengguna, dan status bar memberi tahu hasilnya.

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

- Introduce one clipboard service module as the single owner of copy/clear policy: it receives non-blocking copy/clear requests, chooses available backends, schedules a 120-second deadline, and clears on expiry, lock, or quit. Views and key handlers never write clipboard escapes or spawn clipboard commands directly. `ClipboardService::copy` returns immediately with a `CopyToken`; background coordinator/worker threads perform backend calls and publish `ClipboardEvent::{Copied, CopyFailed, Cleared}` results that the app polls on every tick. `clear`, expiry, lock, and quit dispatch background clears without waiting; `flush` is used only at shutdown with a bounded wait so the process can still complete an in-flight clear before exiting.
- Clipboard backends are a system-boundary abstraction with a small contract: probe availability, write text, clear, and report success/failure without blocking the UI event loop indefinitely. Backend process execution is time-bounded; a hung `wl-copy`/`xclip`/`xsel` must not freeze the TUI. Per-backend read/write operation locks plus monotonically increasing copy generations and active-backend ownership ensure a timed-out old worker cannot leave an old secret untracked or wipe newly accepted content without coherent cleared-state tracking; a stale write that completes late always self-clears, and if it overwrites a newer accepted copy the service clears that backend and disarms/reports cleared state rather than leaving an untracked secret.
- Backend candidates on Linux:
  - Wayland native clipboard via `wl-copy` when a Wayland session is available, with clear via empty write/`--clear`.
  - X11 native clipboard via `xclip` or `xsel` when an X display is available, with clear via empty input/`--clear`.
  - OSC 52 terminal escape written to the terminal output, with clear via empty OSC 52 payload.
  All usable candidates are attempted for a copy (not first-success-only) so terminal fallback and native tooling cover each other; the service records which backends accepted the write. Clear is sent to every backend that accepted. Copy succeeds if at least one backend accepted; otherwise an error is surfaced and no deadline is armed.
- Clipboard content is moved from the caller-supplied value into per-backend workers and dropped after each backend write returns; the service stores no payload, only backend handles, active-generation ownership markers, and the expiry timestamp. Events, errors, status, and metadata never include the copied text. Existing secret exposure/reveal behavior in the TUI is unchanged.
- Auto-clear deadline is a fixed 120 seconds measured from copy initiation (`clock.now()` captured before backend work), not from when a slow backend finishes; it is independent of the auto-lock setting. Repeated copy replaces content and resets the deadline from its own initiation time. The main loop's periodic tick polls the service so expiry fires automatically while the app remains running, within one tick of the deadline. Slow or timed-out writes therefore cannot extend expiry past 120 seconds from copy initiation.
- Lock and quit call the service's immediate clear (before dropping Vault data where applicable); the pending deadline is cancelled after clear. Clear is idempotent and safe with no active copy.
- Because OSC 52 is write-only and native clipboard ownership cannot be observed uniformly, expiry clear is unconditional while a Racktui copy is active; clearing replaces current clipboard content with empty content. This guarantees secret removal at the cost of possibly clearing another app's content copied inside the 2-minute window; documented as an explicit trade-off.
- Status feedback: successful copy sets one of the non-secret glossary statuses "Host password copied to clipboard; clears in 2 minutes", "Key public copied to clipboard; clears in 2 minutes", or "Key private copied to clipboard; clears in 2 minutes"; while pending it shows a non-secret copying message ("copying Host password...", "copying Key public...", "copying Key private..."); auto-clear or stale-cleanup clearing sets "clipboard cleared"; backend failure sets an error status ("clipboard copy failed: all backends failed") without secret content. Status text uses glossary terms Host and Key without awkward "Key public key" repetition. Existing Host/Key statuses remain; Terminal Selection copy statuses and its lifecycle are specified in [0017-terminal-selection.md](0017-terminal-selection.md).
- Existing copy entry points (Host password, Key public key, Key private key) are rewired to the clipboard service and keep their existing shortcuts/action buttons. No new clipboard UX beyond the reported status and lifecycle is required in this spec; Terminal Selection is specified in [0017-terminal-selection.md](0017-terminal-selection.md) and uses the same service and lifecycle.
- Clipboard backend tooling is optional at runtime; no hard dependency is added to the application or Debian package (`Depends` stays `libc6`/`libgcc-s1`; `wl-clipboard`/`xclip`/`xsel` remain optional detection). The service detects tools/session availability at call time without failing startup when they are missing, and a no-backend/headless copy fails cleanly with no deadline.
- Public test seam: `ClipboardService::new(backends, clock)`/`with_timeout` accept injected `ClipboardBackend` and `Clock` implementations; `copy -> CopyToken`, `poll_event`/`poll_events`, `clear`, `poll_expiry`, `has_active_copy`, and `flush` expose deterministic lifecycle behavior without touching the real clipboard or wall clock.

## Testing Decisions

- A good test verifies observable clipboard policy through a public seam, not internal helper functions or real system clipboard state: given a copy and a controlled clock, the correct backend operations happen and clear happens at the deadline/lock/quit.
- One new seam is proposed: the public clipboard service interface with injected backend implementations and injected time. Backends are faked at the system boundary (recording writes/clears and simulating availability/failure/hang); tests do not depend on a real Wayland/X11 session or terminal OSC 52 support.
- Test cases to cover at this seam:
  - copy writes the text to every available backend and arms a deadline of 120 seconds;
  - content is not cleared before 120 seconds and is cleared exactly when the clock reaches 120 seconds, including when a slow backend call advances fake time before returning;
  - repeated copy updates backends and resets the deadline to 120 seconds from the new copy, clearing stale backends;
  - lock/quit call immediate clear and cancel the pending deadline without blocking the key handler; expiry tick also dispatches clear non-blockingly;
  - clear sends empty content to every backend that accepted the copy (including mixed native + OSC 52);
  - fallback combinations: native unavailable/OSC 52 accepted; native accepted/OSC 52 unavailable; all backends fail -> copy fails, no deadline armed, no later clear;
  - no-backend/headless copy fails cleanly without crash or deadline;
  - clear is idempotent with no active copy and after deadline expiry;
  - events/errors/status metadata never contain the copied payload and the service stores no payload after dispatch;
  - timed-out/rapid-copy late-write race: copy A hangs, copy B succeeds, releasing A never leaves secret A and leaves B or coherent cleared state without untracked active deadline;
  - hung/failing backend returns failure/timeout without blocking the service's caller;
  - terminal-tab open/close, tab focus, and module switches while unlocked do not cancel the pending clear deadline;
  - existing Host/Key copy actions trigger the service at their current UI seams.
- Prior art: existing integration specs for Vault, Storage, Domain, and SSH/SFTP/Tunnel boundary use public seams and injected/fake external boundaries; this seam follows the same pattern with a fake clipboard backend and deterministic clock instead of real OS clipboard.
- Optional manual/PTY smoke check with a real terminal supporting OSC 52 can validate the terminal path, but is not the only automated gate; automated tests must pass headless.

## Out of Scope

- Clipboard history, clipboard managers, or reading clipboard content back into Racktui (Master Password paste is covered by [0013-master-password-entry.md](0013-master-password-entry.md)).
- Copying arbitrary terminal buffer text outside Terminal Selection (Terminal Selection copy is covered by [0017-terminal-selection.md](0017-terminal-selection.md)), or other new UI copy commands not already present (unless covered by existing Host/Key copy actions); Backup Code copying is covered by [0009-terminal-workspace-and-codes.md](0009-terminal-workspace-and-codes.md).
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

All tests live in `tests/specs/clipboard_spec.rs` at the `racktui::clipboard` public seam (plus the `App` boundary for Host/Key and TUI lifecycle integration). Every service test injects fake backends and a fake clock through `ClipboardService::new`/`with_timeout`, proving the public injectable seam (user story 31).

- `copy_writes_every_available_backend_and_arms_120s_deadline` — user stories 1–3, 7–10, 13, 31, 32; all usable backends attempted, unavailable skipped, copy arms 120s deadline.
- `content_stays_until_120s_then_clears_at_exactly_120s` — user stories 4–6, 14, 24, 31, 32; usable at 119s, clears at exactly 120s, idempotent expiry poll.
- `repeated_copy_updates_backends_clears_stale_ones_and_resets_deadline` — user stories 5, 19, 28, 31; repeated copy resets deadline and clears backends that no longer accept the new value.
- `fallback_combinations_cover_native_and_osc52` — user stories 7–10, 22, 31, 33; native unavailable/OSC 52 accepted and native accepted/OSC 52 unavailable.
- `all_backends_failing_returns_error_and_arms_no_deadline` — user stories 11, 12, 21, 31; failure is non-secret and schedules no later clear.
- `clear_targets_only_backends_that_accepted_and_is_idempotent` — user stories 17, 18, 31; clear only accepted backends, idempotent with no active copy.
- `both_native_and_osc52_are_cleared_at_deadline` — user stories 18, 24, 31; mixed native + OSC 52 cleared at expiry.
- `failed_repeated_copy_clears_old_value_and_disarms_deadline` — user stories 12, 19, 31; failed replacement clears old value and cancels timer.
- `hung_or_failing_backends_time_out_without_blocking_caller_or_arming_deadline`, `hung_backend_does_not_prevent_other_backend_from_accepting_copy` — user stories 10–12, 17, 22, 23, 31, 33; dispatch returns immediately, bounded timeout/failure, late completion self-clears without leaking, remaining backend succeeds.
- `copy_with_no_backends_fails_without_deadline_or_crash` — user stories 11, 12, 22, 31, 34; constructor starts without clipboard tools and a real headless/no-backend copy fails cleanly with no deadline; paired with Debian verifier rejecting any mandatory clipboard-tool dependency (see 0005 Test Mapping).
- `osc52_writes_valid_base64_escape_and_empty_clear_escape` — user stories 9, 35; `\x1b]52;c;<base64>\x07` write and `\x1b]52;c;\x07` clear format.
- `service_events_and_errors_never_contain_payload` — user stories 20, 21, 31; service keeps no payload metadata and events/errors/debug never contain copied text (payload lives only on backend workers until write returns).
- `deadline_starts_at_copy_request_not_backend_completion` — user stories 4, 6, 23, 31, 32; fake clock advances during a blocked backend write and clear still happens at 120s from copy initiation.
- `timed_out_copy_late_write_cannot_overwrite_newer_copy` — user stories 4, 19, 22, 23, 31; copy A hangs, copy B succeeds, releasing A leaves B or coherent cleared state with no old secret A and no stale success event/untracked deadline.
- `host_and_key_copy_shortcuts_use_clipboard_service_with_non_secret_status` — user stories 1–3, 13, 21, 26, 27, 31, 36; Host password/Key public/Key private shortcuts use service, glossary status wording, non-secret status.
- `app_tick_auto_clears_at_120s_across_module_switch_even_with_auto_lock_disabled` — user stories 14, 24, 25, 28, 36; tick auto-clear persists across module switches independent of auto-lock.
- `clipboard_lifecycle_survives_terminal_tab_focus_and_module_changes_while_unlocked` — user stories 24, 28, 29; opening/closing terminal tabs and switching focus/module while unlocked keeps the pending clear deadline intact.
- `copy_failure_shows_non_secret_error_and_arms_no_deadline` — user stories 11, 12, 21; app status error hides payload and no timer armed.
- `hanging_copy_does_not_block_key_handler` — user stories 22, 23; copy shortcut returns quickly while backends hang, later completes non-secretly.
- `hanging_clear_does_not_block_tick_lock_or_quit` — user stories 16, 23, 24, 30; expiry tick, lock, and quit dispatch clears without blocking UI input; shutdown flushes bounded clear.
- `lock_clears_clipboard_immediately_and_cancels_pending_deadline` — user stories 15, 17, 30; immediate clear on lock cancels deadline.
- `quit_clears_clipboard_immediately_and_cancels_pending_deadline` — user stories 16, 17; immediate clear on quit cancels deadline.

