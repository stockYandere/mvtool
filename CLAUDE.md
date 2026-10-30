# Instructions for Claude

## User preferences
- Send a push notification (PushNotification tool, status "proactive") at the end of
  **every** response in every chat, no matter how short the task or answer.
  Keep it to one line under 200 characters saying what finished or what needs the user.
- Talk to the user in Korean.
- Update `docs/MANUAL.md` only when the user asks for it. Feature work alone is no reason to touch it.

## Project
MV Tool: a Rust (egui) photo music-video editor. See README.md for layout and commands.
Before committing: `cargo fmt --all`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`.
