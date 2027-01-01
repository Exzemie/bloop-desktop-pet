# Bloop in Rust, stage 1: the pet

**Why:** Bloop runs all day, and should use less memory and processor time. Today's app (4.3.0) takes 135-155 MB and 6% of
a core at rest with the extras off, and about 290 MB with them on.

## Approaches

| | At rest | Trade-off |
|---|---|---|
| Tauri with today's whole interface | 116 MB, 7% (measured) | Least work, small saving: it is still a browser |
| **Rust pet, today's chat opened on demand (chosen)** | 2 MB, 1% (measured) | The pet's drawing has to work without a browser |
| Everything in Rust | not measured | Chat and settings written again, for little more than the second gives |

The user left the choice to the builder on 2026-12-30.

## How it works

- `rust/bake` draws every pose once with today's `cat.js`, `smooth.js`, `fx.js` and `style.css`, and saves the pictures in
  `pet-frames.bin` next to `state.json`. It runs again when the look, theme, size or screen scaling changes. New looks and
  animations keep being made in JS and CSS. A new state also needs a line in `rust/bake/main.js`. All of them take 4-15 seconds,
  so the standing pose is saved first and shown after about one.
- `rust/src` plays those pictures in a see-through window: resting, walking, tricks, chasing, dragging, falling, petting, napping.
- Speech bubbles, stretch and water nudges (with a Windows notification) and the tray icon are in Rust too. The pet's lines come
  from `renderer.js` through the pictures file, so there is one copy of them.
- Roaming looks only at the part of the screen the pet may climb, in half detail, before a jump, after a drop and every 4 seconds
  on a ledge. `perches.rs` is a port of `perches.js`.
- A click starts today's app with `--companion=chat` in the same spot. It prints `bloop:ready` when it is drawn and
  `bloop:at x bottom` when it leaves. It leaves once the chat is closed and nothing is running (a task, a pomodoro, a bubble).
- Hold-to-talk: `talk.rs` watches the Copilot key and `audio.rs` records while it is held, so nothing is lost while the chat
  opens. The recording goes to today's app through a pipe (never to disk), which turns it into text as before. The app then
  does not start its own key helper or music listening.
- Music: `music.rs` hears the speakers and finds the level, beat and tempo with the same numbers as the web page did. In
  silence it only asks the speakers once a second how loud they are. `media.rs` is the song and its buttons, `panel.rs` draws them.
- The dancing body has its own poses for each height (`BOUNCE` in `rust/bake/main.js`, `HEIGHTS` in `rust/src/main.rs`).
- The conversation is put away when it leaves and shown again at the next opening (kept up to 12 hours, and not at all when
  "Save chats" is off).
- A due reminder or scheduled task starts it with `--companion=due`.
- `state.json` belongs to today's app whenever it runs. While it does not, the Rust pet changes two things in it: the hunger,
  mood and bond numbers, and peek mode (from its menu, or when it is dragged out). It never writes over a damaged file.
- Hunger and bond (`care.rs`), typing reactions (`talk.rs` counts keys, never which), peek mode and the pinned note follow the
  rules in `renderer.js`. The look's own voice comes from there too, as a sound in the pictures file.
- Coding agents: `agents.rs` watches Claude Code's session files and listens on 127.0.0.1:47321, as `agentwatch.js` and
  `main.js` do for the app on its own. While the chat is open, what the pet has to say about them goes into the chat.
- Remarks by the AI: every half hour or so today's app starts without a window (`--companion=remarks`), asks for eight at once and
  leaves. When there is no AI it may use, the pet says its built-in lines and asks again after 6 hours or after the next chat.
- Screen readers: `uia.rs` tells them what is in the chat and lets them use it. New answers are read when they are complete.

## Not in the Rust pet

Dragging the music panel's corner to resize it (use the size in Settings), and the rest of today's right-click menu (tricks,
looks, themes, AI model): those are in the chat and its settings.

## Next stages

1. Done: speech bubbles, nudges and roaming.
2. Done: hold-to-talk, music and the song panel. The speech model still runs in today's app.
3. Done: screenshots, the list of buttons, mouse, keyboard and Bloop's own pointer. The chat starts `bloop-pet.exe --hands`
   (`hands.rs`, `eyes.rs`, `pointer.rs`) in place of two PowerShells and two hidden browser windows; the requests are the same as
   the PowerShell ones, which stay as the way for the app on its own, and if the helper cannot start. Still in today's app: the
   permission checks, talking to the AI, the Stop bar (only when the chat is hidden), and screen brightness.
4. Done: the chat and settings. Rust draws them (`chat.rs`, `rows.rs`, `ink.rs`, with Direct2D); typing is Windows' own text box.
   The chat's logic was not rewritten: `renderer.js` runs in the app's main process on a small stand-in page (`page.js`,
   `headless.js`), so there is no browser engine. Changed rows go to Rust as `bloop:view` lines, clicks come back over a pipe.
   Today's window still opens for painting the pet, and with `BLOOP_OLD_CHAT=1`.
   Speech to text opens a hidden window with the model, only while hold-to-talk is in use.
   Measured, old to new: at rest 129 to 45-48 MB, answering 170 to 51-55 MB, computer task 202 to 67-76 MB.
5. Built, not yet released: one Windows installer with both parts. `Bloop.exe` starts `resources\bloop-pet.exe` and leaves
   (`--classic` runs today's app whole); the pet starts it again when it needs it. `build/installer.nsh` closes the pet before an
   update or uninstall. Tried as an unpacked app with a new profile; the installer file itself and the GitHub workflows have not run.
6. Done: the AI, its tools and rules, and computer control no longer need Electron. `bloop-pet.exe --brain` (`js.rs`) runs the same
   JavaScript as macOS and Linux in QuickJS, a small engine; `js/host.js` gives it what it knows from Node and Electron, and `http.rs`
   (web requests) and `sys.rs` (question boxes, saved keys, clipboard, dates) do the work. Rewriting that code in Rust would have
   meant two copies of every rule. It is a process of its own, with the lines and pipes the app used, so a fault in it cannot take the
   pet along and its memory is free again when it leaves.
   - Electron starts only for a real web page (Bloop Browser, speech to text), installing an update (`helper.js`, told what to do over
     a pipe), painting the pet, and drawing its pictures.
   - Saved keys keep Electron's format, so `--classic` and an older version can still read them.
   - `providers.js` talks to Claude with plain web requests, because the official SDK needs Node.
   - The chat's view is sent at most every 80 ms, and only what changed.
   - Measured, before to after this stage: at rest 45 to 19 MB, answering 50 to 25 MB, computer task 70-86 to 38-43 MB. Processor, of
     one core: answering 30% to about 17%, computer task 43% to 22%.
   - Not tried: MSVC builds of the engine (GitHub's Windows machines use that), and a real update through `helper.js`.
7. macOS and Linux still get today's app. Everything in the shared JavaScript reaches them as it is. For the Rust version they need their
   own windows, drawing, sound, mouse and keyboard, and `http.rs`/`sys.rs`; `js.rs` and `host.js` have only small Windows parts.
