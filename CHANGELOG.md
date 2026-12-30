# Changelog

## Unreleased
- Bloop notices when its clicks lead nowhere: after 3 clicks that change nothing, or 10 clicks in a row, the AI is told to try another way; after 6 or 30 it stops and says so. The chat now shows where each click went.
- Word and board games in the browser: the AI gets the board as the page describes it ("1st letter, C, absent") instead of judging colors, and waits until a result is fully revealed before it looks.
- A page's on-screen keyboard is no longer offered as buttons, so the AI types whole words instead of clicking letter by letter.
- Fewer tokens per request: follow-ups get the kinds of tools just used instead of all of them, "on screen" counts as a computer task, and screenshots and skills leave one line in the chat instead of a long note.
- Token counts in /usage are no longer too high with servers that repeat a running total in every chunk of a reply.
- Cloudflare: requests carry a random session label, so they can reuse the cached start of the chat more often.
- Less overthinking in computer tasks: thinking has a limit per step (set by Reasoning effort; High has none). Past it, Bloop keeps the model's notes and tells it to act. Clicking the plain page no longer says a field is ready.
- Fixed background typing when the text ends with Enter (a Wordle guess, for example): the letters now arrive as key presses too, and text with several lines keeps its order.
- Clicks land where the AI means with Gemma, Gemini and Qwen 3: these models answer on a 0-1000 grid, which Bloop used to read as pixels.
- Computer control sends much less per step: only the newest look at the screen is kept (old lists of clickable items used to pile up), tasks get only the tools they need, and when nothing changed the AI gets a one-line note instead of a new picture.
- Sharper views: in background mode the picture shows only the window Bloop works in, and the AI can zoom into part of the screen to read small text. New setting Screen pictures (Smart, Light, Sharp).
- Fewer round trips: the AI can send up to 6 steps in one reply, and later clicks are skipped if the screen changed a lot in between. A fresh picture also follows waiting and opening apps or sites, and wait can watch for the screen to change (up to 60 s) without using requests.
- Loop guard: when a model's thinking goes round in circles, Bloop stops it and asks again with thinking off; a reply that keeps repeating itself is cut off with a note.
- Background typing reaches Chrome, Edge and other Chromium apps behind your other windows, including pages that listen for key presses (Wordle and other games). Letters and digits now go as key presses with their case kept.
- Reasoning effort has an Off option (no thinking, fastest) where the model allows it; gpt-oss goes to low.
- The chat no longer pulls you down while Bloop is working: scroll up to read, and it follows new text again once you scroll back to the bottom.
- Reasoning effort for every provider (Settings > AI > Reasoning effort): low, medium or high, sent to models that reason (gpt-oss, o-series, Gemini, Qwen3, Gemma 4…) as `reasoning_effort` (`reasoning.effort` on OpenRouter, a think level for gpt-oss on Ollama). If a provider refuses it, Bloop drops it and asks again.
- Cloudflare Workers AI as a provider (free plan: 10,000 neurons a day). Settings asks for your Account ID and an API token; the model list shows Cloudflare's text models, and what each can do (function calling, reasoning, vision) is read from Cloudflare's catalog.
- More AI providers: Cerebras, Fireworks AI, NVIDIA (build.nvidia.com), Hugging Face Inference Providers and SambaNova Cloud, next to Groq, Mistral, DeepSeek, xAI and Together. `/ai hf`, `/ai nim` and `/ai samba` work as short names.
- The AI safety check can use its own provider and model (Settings > Computer control > Safety check AI): the chat AI, a model on this computer, or any cloud provider with a saved key, such as Groq for near-instant checks.
- The AI safety check now looks for risk instead of proof of safety: ordinary steps run, and only a risky one (deleting, spending, sending or posting to people, settings, installs, private data, or something you did not ask for) asks you. It also checks Enter in step-by-step mode and in tasks you approved yourself, so plain Enters (a search, a game guess, a field in the app you asked about) stop asking. "Enter / submit: Ask every time" still always asks.
- Work in the background (Windows, on by default; idea from Freefall): Bloop picks one window per task and works in it without your mouse or keyboard, so you can keep using the computer at the same time, even in front of that window. Buttons, checkboxes, tabs and links are pressed through Windows UI Automation, text goes straight into fields, scrolling goes to the window directly, and your pointer never moves. When other windows cover it, the screenshot shows Bloop's window pasted on top. focus_window switches the window Bloop works in without bringing it forward. Ctrl/Alt/Win shortcuts still need its window in front, and dragging still borrows the mouse. Turn it off in Settings > Computer control.
- Instant commands (idea from Freefall): "scroll down 3", "page up", "again", "a little more", "next tab", "go back", "reload", "undo", "find", "press ctrl+t" and "type hello" run at once with no AI call, even with the AI offline, and still ask permission the usual way. Anything longer goes to the AI as before.
- Live view for computer control: once the AI has looked at the screen, Bloop attaches a fresh screenshot after every click, scroll, Enter or shortcut (not after plain typing), so the AI no longer has to ask for one.
- Screenshots come from a screen stream kept open in a hidden window while Bloop works (about 15 ms each instead of about 200 ms), and wait until the screen has finished reacting to the last action (0.4 to 1.5 s) instead of a fixed pause.
- Your mouse comes first: if you move it while Bloop works, Bloop waits until you stop, then looks again before acting.
- An Enter that you did not confirm yourself now counts down for 3 seconds on Bloop's pointer; moving the mouse or Ctrl+Shift+K cancels it.
- Bloop's pointer shows what Bloop is doing, can circle and label a spot on screen, and has a speed setting (Settings > Computer control > Pointer speed).
- A Stop button sits at the top of the screen while Bloop works on the computer.
- Messages you type while Bloop is working are added to the task in progress instead of waiting.
- Clicks, key presses and typing run through a PowerShell kept open during a task: a click takes about 0.15 s instead of about 1 s.
- The screenshot after a click shows a red ring where the click landed, and the AI is told when the screen did not change.
- On Windows, each screenshot lists what can be clicked in the window in front (buttons, fields, links, menus, tabs), with matching yellow numbered tags drawn on it; the AI clicks one with the new click_element tool. Models that cannot see images get the list alone. With "Let cloud AI see screenshots" off, the list is withheld too.
- Several screens: Bloop works on the screen with the window in front (or your mouse), and its pointer follows.
- The Stop button now sits on the pet while it is on screen (a bar at the top of the screen when it is hidden).
- Settings > Computer control > Screenshot size: 768 px for faster local models.
- "You have the mouse" now needs a deliberate move, not a palm brushing the touchpad.

## 3.1.0
- Added explicit Obsidian vault selection and bounded Markdown list/search/read/create tools.
- Added user-managed app allowlist and confirmation before every app launch.
- Added prompt-injection guidance for untrusted imported content, plus path/symlink boundaries and no-overwrite note creation.
- Added `/obsidian`, `/obsidian off`, `/apps`, `/apps list`, and `/apps remove <name>`.
- Website access remains open/search-only with native confirmation; browser DOM automation and arbitrary shell access are intentionally not included.


## 3.2.0
- Web search now returns DuckDuckGo result titles, URLs, and snippets to the local model after confirmation.
- Added a visible isolated Bloop Browser with page reading, text finding, scrolling, safe field filling, link navigation, and guarded form submission.
- Browser page content and search snippets are explicitly treated as untrusted data.
- Browser has no Node integration or preload; navigation is restricted to HTTP/HTTPS.
- Form submission requires an explicit submit-like action in the latest user message plus a native confirmation; password/payment-sensitive forms are blocked.
- Kept arbitrary shell execution and unrestricted desktop control unavailable.

## 3.3.0
- Notes Bloop creates are now Markdown (`.md`), so they show up in Obsidian when `Documents/Bloop Notes` is opened as a vault. Old `.txt` notes still list/read fine.
- Removed the reply length cutoff and the "[Cut short]" message; replies run until finished or until you press Stop.
- Speech/thought bubble is larger (wider, taller, scrolls if extremely long) and no longer truncates text at 200 characters. The window got a bit taller/wider to fit it.

## 3.4.0
- New computer control: see the screen (screenshots for vision models), mouse, keyboard, system (volume, brightness, open files/folders, clipboard read, lock, sleep) and shell commands.
- Adjustable permissions in Settings > 06 / Computer control: each category can be Off, Ask once per session, or Ask every time. Shell commands are Off or Ask every time.
- Risky actions (Enter / submit, delete and close shortcuts, Win/Cmd shortcuts, sleep, opening programs or scripts, shell commands) always ask every time and can never be approved for a whole session; they can also be blocked entirely.
- `/control` shows status, `/control on|off` toggles, `/control revoke` clears session approvals. Panic key Ctrl+Shift+K stops Bloop, kills running commands and revokes approvals.
- More tool rounds per request (14) so Bloop can look, act and verify. Only the newest screenshot is kept in context.
- Needs: Windows (PowerShell, built in), macOS (Accessibility + Screen Recording permission), Linux (xdotool, X11).

## 3.4.1
- Fixed "action successful but nothing happened": some models only *say* they did something. Bloop now (a) recovers tool calls that models print as JSON text and runs them, (b) shows a warning when a reply claims an action but no tool ran, and (c) tells you when the selected model cannot use tools at all.
- New `/selftest` checks the model's tool/vision support, Obsidian vault, notes folder and computer-control helpers (including a test screenshot).

## 3.4.2
- Bloop Browser now opens centered and in front of other windows (it used to hide behind the always-on-top pet/other apps). "Open <site>" now uses your normal browser; Bloop Browser is only used when Bloop must read or click through a page.
- Multi-step tasks: if a model announces the next step but stops, Bloop nudges it to continue (up to 3 times per request), and the prompt now asks for every step to be finished.

## 3.5.0
- Apps: new Blacklist mode (default). Bloop can open any installed app by name with no prompt, except a blocklist you edit (terminals, shells and the registry editor are blocked by default). Whitelist mode keeps the old approved-apps-only behaviour with a confirmation each time. Switch in Settings > 07 / Apps, or `/apps mode whitelist|blacklist`, `/apps block <name>`, `/apps unblock <name>`.
- Fewer "brain hiccuped: unknown error" messages: thinking is turned off (it left some models with an empty reply), empty replies and malformed tool calls are retried, timeouts are more generous, and real error reasons are shown (for example when Ollama is unreachable or out of memory).

## 3.5.1
- Fixes chat "loading forever" on slower PCs: the prompt had grown very large (about 35 tool definitions plus a long rulebook sent with every message). Now only the tools a request could need are sent (plain chat sends none), the long rules are only sent for action-type requests, and the context window is set explicitly so the prompt is not cut off.
- Shows a "still waking up" note after 10 s with no reply, so a slow first load is not mistaken for a hang.
- `/selftest` now times a tiny chat test and suggests a smaller model if the PC is slow.
- If a model rejects the "thinking off" option, Bloop retries without it.

## 3.6.0
- BPM: new tempo detector. It measures how the music's spectrum rises (about 100 times a second), finds the repeating beat over the last ~8 seconds, prefers everyday tempos, and only changes the shown number after several readings agree. Result: far steadier and more accurate.
- The message box is now multi-line: it grows as you type (up to ~8 lines, then scrolls). Enter sends, Shift+Enter adds a new line.
- New "Show AI reasoning in chat" toggle (Settings, or `/think on|off`). Shows a dashed THINKING block above the answer that folds away when the answer starts; click it to reopen. Needs a reasoning model (qwen3, deepseek-r1).
- The chat window is resizable: drag its top edge, right edge, or top-right corner. The size is remembered. (Reset all settings restores 360x580.)

## 3.7.0
- Bigger reasoning block: it is full chat width, shows about 4 lines folded, and opens to as much as 460 px while streaming or when clicked.
- Music panel upgrade: while music plays, the panel is wider and has the song name above previous / play-pause / next buttons on the left, a seekable time bar under them, and the spectrum with BPM and a volume slider on the right. The window widens automatically while it is shown (so it never covers the cat), and the panel flips to the left side when Bloop is on the right half of the screen.
- Each part can be switched on or off in Settings (song name + controls, time bar, volume slider). With all three off you get the original small spectrum and BPM.
- Song info and controls come from your media session: Windows (any app that reports to the system media controls), macOS (Spotify or Music), Linux (needs playerctl). The volume slider sets system volume.

## 3.8.0
- Music panel sync: the play/pause button and time bar now stay in step with the player. A button press updates the panel instantly and ignores the player's stale "old state" reply for a moment, time freezes exactly where it was when you pause, small timing jitter is smoothed, seeks are held until the player catches up, and Bloop re-checks the player shortly after each command.
- Computer control, middle ground ("On its own", now the default): when a request needs the computer, Bloop asks ONCE ("Let Bloop carry out this task by itself?") and then looks, clicks, types and verifies on its own for up to 40 steps without walking it through each one. Switch back to the old behaviour in Settings > Computer control > How Bloop works.
- Pressing Enter / submitting is a separate setting (allowed during an approved task / ask every time / block). Delete and close shortcuts, Win/Cmd shortcuts, sleep, opening programs and shell commands still ask every time.
- It stops itself if it repeats the same action 3 times, nudges itself on when it announces a step or asks "shall I continue?", and condenses old steps so long tasks fit in the model's memory. Ctrl+Shift+K still stops everything.
- Goals like "play my workout playlist" or "turn the volume down" now get the full toolset even if they name no tool.



## 3.9.0
- **Smooth pets (not dot-matrix):** nine soft vector characters: blob, kitty, pup, bunny, fox, panda, penguin, frog and ghost. Pick one in Settings, the right-click menu (Look) or `/look <name>`. Fur colour, kitty/pup patterns, themes and size all work on them, and each has its own voice.
- **OLED eyes redrawn:** one even bezel instead of stacked borders, a recessed screen with a symmetric 20 x 14 dot grid (equal margins around the eyes and mouth), a soft glow, a status LED, and new faces (sad, heart eyes, blush).
- **About 20 new behaviours:** wave, yawn, scratch, sneeze, hiccup, groom, eat, play ball, read, sip coffee, chase a butterfly, look around, sad/hungry, startle, backflip, peekaboo, bow, beg, roll, disco, love. Bloop does them on its own (Settings > Random antics) and waves when your cursor first visits.
- **Things to do:** `/feed`, `/play`, `/pet`, `/hug`, `/trick <name>`, `/status` (mood and bond level), `/wear` (party hat, crown, wizard hat, bow, shades, halo), `/rps`, `/guess`, `/fortune`. Hunger and bond level are saved; turn them off with Settings > Hunger and mood.
- Right-click menu: Feed me, Play ball, Tricks, Dress up, grouped Look list.
- **Fixed:** the AI reasoning box shrinking to a sliver after a few questions (chat messages were allowed to flex-shrink).
- **New:** the music panel can be resized. Drag its outer top corner, or use Settings > Music panel size (70 to 160%).
- **Drawn as switch:** every pet can now be drawn as **pixelated** (square pixels) or **dot-matrix** (round dots); the new pets can also stay **smooth**. Settings > Drawn as, right-click > Drawn as, or `/render pixel|dots|smooth`. Works live with all animations.

## 3.9.2
- **Bloop now knows its abilities.** Every prompt (including plain chat) lists what it can do, and tells it to use its tools instead of saying it cannot. `/abilities` shows the same list.
- **Tools are picked up more often:** weather, latest news, prices, scores, "can you / please / for me" style requests, and more verbs now send the tools, so fewer requests fall through to a plain text answer.
- **Fixed the pet vanishing when you click another window:** it could end up underneath the other window. It now re-asserts its always-on-top position when focus changes and every second (without stealing focus), restores itself if minimized, and shows over full-screen apps on macOS. Turn off Settings > Always on top to disable.

## 3.9.3
- **Stronger stay-on-top.** Electron skips `setAlwaysOnTop(true)` when it is already on, so 3.9.2 could not win the top spot back from another window. Bloop now switches it off and on again when focus moves to another window (and again 0.2 s and 0.8 s later, once that window has settled) and every ~3 s, and nudges to the top every 0.7 s.
- **Bring to front, always works:** `Ctrl/Cmd+Shift+B` from anywhere, the tray menu item, or `/front`.
- macOS: runs as an accessory app (no Dock icon) so the pet can float over full-screen apps and every Space.

## 3.10.0
- **`/update`**: checks GitHub for a newer release and shows what's new; `/update now` installs it. It adapts to how you installed Bloop: an installer build updates itself (electron-updater), a git clone runs `git pull --ff-only` and `npm install` then restarts, and an unzipped download opens the release page. Every install step asks first in a native dialog. `/version` shows what you're on.
- Bloop mentions a new version once (Settings > Check for updates daily, on by default; contacts only api.github.com).
- **Installers:** `npm run dist` builds an installer locally, and the included GitHub Actions workflow builds Windows, macOS and Linux installers whenever you push a tag like `v3.10.0`.

## 3.10.1
- **App icon** (`build/icon.png`) used for the Windows/macOS/Linux installers.
- **`Start Bloop.vbs`**: double-click to start Bloop from a source folder with no terminal window.

## 3.10.2
- Installer build no longer needs Python or Visual Studio build tools: `npmRebuild` is off (the optional `uiohook-napi` module ships prebuilt binaries) and its files are kept unpacked so they load from the installed app.

## 3.10.3
- Update checks point at the project repo. Releases are published automatically (not left as drafts), so `/update` and the installed app's auto-update can see them.

## 3.11.0
- **Formatted replies.** Code in an answer now comes in a proper block with a **Copy** button, and `inline code`, **bold**, headings and bullet lists are drawn instead of showing raw ``` and ** markers. Built from text nodes only, so a reply can never inject markup.
- **Type `/` to browse commands.** A list of matching commands appears above the message box: Up/Down to choose, Tab or Enter to fill it in, Esc to close. Mistyped commands get a "did you mean" suggestion.
- **Up arrow recalls** what you sent before (in an empty message box), like a terminal.
- **New:** `/retry` asks the last question again; `/todo undo <n>` and `/todo remove <n>`; `/remind remove <n>`.
- **Stays on top, for real.** The old stay-on-top code switched always-on-top off and back on every few seconds and each time you clicked another window; every toggle left the pet non-topmost for ~15 ms, just as the other window was being raised, which is how it slipped underneath. The flag is now never dropped: Bloop re-claims the top spot about three times a second and right after focus changes, waking, unlocking or a display change. If something strips the flag or another always-on-top window covers it, it is back in front within about 0.3 s. The right-click menu is left alone while it is open.
- **Cloud AI brains.** Besides local Ollama, Bloop can now think with LM Studio, Anthropic Claude (through the official SDK), OpenAI, Google Gemini, OpenRouter, Groq, Mistral, DeepSeek, xAI Grok, Together AI, or any OpenAI-compatible server. Pick one in Settings > 00 / AI BRAIN, with `/ai`, or right-click > AI brain. Keys are checked when you save them, encrypted with the system keychain, and never shown again. Tools, computer control, streaming, Stop and reasoning display work with every brain.
- **Lots of AI options:** model (any name the provider offers, with search), thinking effort (Claude), creativity and max reply length, context window (Ollama), personality (Friendly, Playful, Calm, Nerdy, Sassy, Professional, Pirate), reply style, custom instructions, and memory length.
- **Cloud safety and cost controls:** screenshots are only uploaded if you allow it; unprompted chatter stays local unless you opt in; an optional daily request limit; an optional fallback to Ollama when the cloud fails; and `/usage` for today's requests and tokens.
- **Fixed:** the last word or two of a reply could go missing, because the "finished" signal sometimes overtook the final pieces of text. The chat now waits for every piece.
- **Paint your own pattern.** Settings > Paint your own pattern (or `/paint`) opens a big copy of the pixel cat: click or drag to paint its markings in two colors of any shade, with an eraser, a left/right mirror, and "start from" tabby, calico, tuxedo or points. Bloop changes as you paint, and the painting is saved.
- **Coding agents by name.** Pings can say who they are (`/done?agent=claude`), so Bloop says "Claude Code is done (4 min)" and keeps its thinking face until the last of several agents finishes. `/agent` shows who is working; `/agent claude`, `/agent codex`, `/agent cursor` and `/agent other` give ready-to-copy setup; `/agent test` shows the reaction.
- **Peek mode, either side.** `/peek left` / `/peek right` (or Settings > Peek from). While peeking, Bloop now steps fully out for reminders, timers and stretch/water nudges so you can read them, then tucks itself back in.
- **Pomodoro:** `/pomo pause`, `/pomo resume`, `/pomo status`; the pill shows which focus block you are on; today's finished sessions and minutes are counted; and a running or paused pomodoro survives a restart.
- **"Always on top" is easy to see and fix:** it is now a checkbox in the right-click menu and the tray menu, `/top on|off` switches it, Settings warns when it is off, and `/front` points out when it is off (with it off, clicking another window is allowed to cover Bloop).
- **Safer saving.** Settings are written atomically (temp file, then rename) with a rolling backup, so a crash or power cut mid-save can no longer wipe your to-dos, reminders, look and bond level. An unreadable file is kept as `state.corrupt.json` and the backup is used.
- **Fixed:** a reply that broke off part-way (Ollama crashed or stalled) used to just stop with no explanation; it now says why. `/trick` and `/wear` printed a literal `\n`. The message box no longer shows a white scrollbar and a wrapped placeholder, and "AI READY" is no longer cut off by the model list. The chat only auto-scrolls while you are at the bottom, so you can scroll up during a long reply.
- The local coding-agent port (47321) now refuses requests that come from web pages. A second copy of Bloop exits cleanly instead of half-starting.
- For contributors: `npm test` (unit tests) and `npm run check` (syntax, renderers, command list) run in CI; a `.gitignore`; the README is reorganized with a table of contents and its broken code samples fixed.

## 3.12.0
- **Bloop follows Claude Code, no setup.** `/agent watch on` (or Settings > Follow Claude Code) makes Bloop react to what Claude Code is doing: it thinks while Claude Code thinks, reads a book while a tool runs, kneads while it writes its reply, and hops when it finishes. It works for the CLI, the desktop app's Code tab and the editor extensions, by looking only at the kind of the newest entry in Claude Code's own session files (never the text, nothing kept or sent). Off by default. It cannot see the Claude chat tab, or when Claude Code is waiting for approval.
- **More agent states for hooks:** the pet endpoint now also takes `/thinking`, `/tool`, `/writing` and `/waiting` (Bloop asks for attention and sends a notification: "Claude Code needs you"). `/agent claude` prints hooks for all of them, and `/agent test` plays every reaction. A hook and the watcher reporting the same finish no longer announce it twice.
- **Line-art pets.** The nine smooth pets (blob, kitty, pup, bunny, fox, panda, penguin, frog, ghost) are redrawn as minimal line art in the app's own colours: a body in the theme background, lines in the theme text colour, and the accent for noses, blush, tongues and hearts. Dark markings (panda patches, fox socks, a penguin's back, cat patterns) are hatched, and whiskers, fur marks, toe lines and a pup's collar tag keep the detail. They follow the theme (Paper gives a light version, TTY green), a fur colour tints the lines, and every animation, expression and accessory still works. The draw style is now called Line art (`/render line`); pixel and dot-matrix versions thicken the lines so they survive the grid.
- **ASCII draw style.** Any of the twelve looks can be drawn out of text characters: Settings > Drawn as > ASCII, right-click > Drawn as, or `/render ascii`. Lines become `#`, bodies `.` (the original cats also use `:` for fur and `*` for ears and nose), in the pet's own colours, and every animation keeps working.
- **Bloop's own cursor.** When Bloop uses the mouse, its own pointer glides to the spot first and ripples on a click, so you can see where it is about to act. Pick its look in Settings > Computer control (Arrow, Paw, Blob, Ghost, Target, Plus or Hidden); it uses your accent colour, can't be clicked and is left out of screenshots. Your own cursor is put straight back after each click, scroll or drag, and pointing moves only Bloop's cursor.
- **More computer control:** drag with the mouse (`mouse_drag`), list open windows and bring one to the front (`list_windows`, `focus_window`), and wait for things to load (`wait`). Mouse, Keyboard, Screen and System can now be set to **Always allow** (risky actions still ask).
- **AI safety check** (off by default): before a permission dialog, a quick extra AI call can approve a step that is clearly what you asked for and harmless, and the chat says so. It can run on a small local model (Safety check AI, e.g. `qwen2.5:1.5b`). It fails closed, and never approves risky actions, shell commands, clipboard reads, Enter when set to ask, form submits, app launches, or requests that mention buying, paying, messaging, posting, sharing or deleting.

## 3.12.1
- **New logo: the mono cat.** The app icon (installers) is the dot-matrix mono cat on a black rounded square, and the tray icon is the same cat in pixels, both drawn from the pet's own sprite.

## 4.0.0
- Long-term memory, Hermes-style: the AI keeps short notes about you (`USER.md`) and its own notes (`MEMORY.md`) between chats, and edits them with a new `memory` tool.
- Skills: after finishing a multi-step task, the AI saves the steps that worked as a recipe and reuses it next time (`skill` tool).
- `/memory`, `/memory open`, `/memory forget`.
- Fewer tokens: the system prompt is about half as long; Claude uses low thinking effort for plain chat (unless an effort is set); old tool results on long cloud tasks are shortened in one step; `/usage` shows the share of input read from cache.
- After a task of five or more tool calls, Bloop is reminded once to save the steps as a skill.
- Past chats are saved on this computer for 90 days and searchable by the AI (`search_chats`); off switch in Settings > AI.
- Long chats keep a short running summary of the messages that drop off, instead of losing them.
- Scheduled tasks: "every weekday at 8:00, tell me the weather" (`schedule_task` tool, always confirmed); `/tasks`.
- Helper model: a cheaper model for summaries, random thoughts and fortunes, and optionally for chat that needs no tools.
- `more_tools`: when the keyword guess misses, the AI loads the tool group it needs.
- The chat loop moved from `main.js` to `agent.js`, with tests that drive it with a scripted fake AI.
- MCP servers: tools from servers listed in `mcp.json` (Claude Desktop format), sent when a message names the server; non-read-only tools ask first. `/mcp`, `/mcp open`, `/mcp reload`.
- Memory and skill saves after reading outside content ask with Save / Skip buttons in the chat instead of a system pop-up.
- Settings > AI lists what Bloop remembers and its skills, with a delete button on each.
- A memory file over 80% full is tidied by the helper model once per chat; the old file is kept as `.bak`.
- `/bench run`: a short fixed chat that shows tokens, cache share and time per turn.
- Screenshots for computer control are 1024 pixels wide (was 1280): about a third fewer image tokens.
- Shorter tool descriptions for memory, skills, scheduling, chat search and app launching.
- Fixed: taking longer than 90 seconds to answer a permission dialog no longer cancels the request as "stopped responding".
- Skills track how often and how recently they were used (shown in Settings). A skill unused for 60 days rests outside the prompt until used again, the skill list is only sent with requests that may need tools, and Bloop fixes a skill whose steps no longer work.
- Fewer tokens: the time and to-do list moved out of the system prompt, and old messages drop off in steps, so the start of each request stays identical and prompt caching (cloud) or prefix reuse (Ollama) applies.

## 4.1.0
- **Hold the Copilot key to talk** (Windows): Settings > System > *Hold the Copilot key to talk to me*. Hold the key, speak, let go, and Bloop sends what you said. Speech is turned into text on your computer with Moonshine (English) in about a quarter of a second for a short command; the audio is never saved or sent. The speech model (about 65 MB) downloads once from Hugging Face. While it's on, the Copilot key no longer opens Copilot. Pick the **voice model** under the toggle: Moonshine base (default), Moonshine tiny (fastest), Whisper base (most accurate) or Whisper tiny.
- **Fewer Enter prompts.** In a task the AI safety check approved, each Enter now goes to the check too (with the text Bloop just typed) instead of always asking you, so searches and similar steps run on their own. Requests about buying, messaging, posting or deleting still always ask.
- **Steadier safety check on cloud AIs:** if the cloud AI gives no answer within 8 seconds (a free router sometimes picks a model that stalls), the check asks once more, still within 20 seconds in total. An answer of "ask" is never retried.
- **Adjustable step limit:** Settings > Computer control > *Max steps per task* (10 to 200, default 40) sets how many steps Bloop takes on a task by itself before it stops and asks you to say "continue".
- **Fewer false "I keep repeating the same action" stops.** Taking screenshots, waiting, and pressing the same key a few times in a row (like backspace to clear a word) no longer count as a loop. Bloop now stops only when the same action fails the same way three times, or when it does the same thing three times on a screen that hasn't changed, which the old check missed.
- **Safer safety check:** the word "allow" is removed from the step before the check reads it, so typed or on-screen text can't hand it its answer.

## 4.1.1
- **Fewer Enter prompts in games and follow-ups.** The safety check now knows that submitting a guess, an answer or a search on the page you asked about isn't "sending" anything, so Wordle and Krillion answers go through. Short follow-ups like "again" or "another one" now come with your earlier requests, so the check knows what they mean. Messages, posts, sign-ups and purchases still ask.

## 4.2.0
- **Lighter when idle.** With hold-to-talk on, the speech model (about 380 MB) no longer loads at startup: it loads on your first press of the Copilot key and is freed after 10 minutes without talking. Measured idle memory went from about 730 MB to 335 MB. The first sentence after a break takes about 3 seconds longer.
- **Music listening sleeps in silence (Windows).** After 20 seconds of quiet it stops capturing system sound and wakes when your speakers play again, even quietly, using the level Windows already reports. Idle CPU went from about 2.4% to 1.3% of the PC.
- **Calmer.** Bloop rests more and does tricks, dances and zoomies less often. It also walks about half as much, which is the costly part (moving the window).
- **Cheaper resting.** While Bloop rests or sleeps, its frame-by-frame tail, blink and breathing animations are stepped 10 times a second instead of 60. They look the same and take about half the drawing work.
- **Fix:** the music panel's song info now refreshes every second. Before, it only updated after you pressed one of its buttons.
- **Roaming.** A new setting (Settings > Behavior, "Jump onto windows, bars and icons") lets Bloop jump onto edges it finds on your screen: window tops, bars, buttons, icon rows. It walks along them, falls off the ends and drops down when a window moves away. By default it skips text and stands only on solid lines, bars, buttons and icons; "Stand on" lets it use text too. "How high it can go" keeps it near the bottom: the bottom sixth of the screen by default, up to anywhere. It looks at the screen only before a jump and every 4 seconds while standing on something; the screenshot stays in memory.
- **Search past chats.** A search box in Settings > AI, under "Save chats", finds your saved chats as you type and shows the date, what you asked and what Bloop said.
