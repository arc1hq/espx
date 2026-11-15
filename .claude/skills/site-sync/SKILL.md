---
name: site-sync
description: Before or during an espx release, find what changed since the last tag and update ~/personal/espx.dev to match, including the docs, the home page's app drawing, and the desktop screenshots and recordings. Use whenever a release is being prepared, scripts/release is about to run, or the user asks whether the website is out of date.
---

# Sync espx.dev with a release

The website lives in `~/personal/espx.dev`. Read its `AGENTS.md` first. Its rules apply to every edit there.

## 1. Find what changed

```sh
last=$(git describe --tags --abbrev=0)
git diff --stat "$last"..HEAD -- crates schema README.md CHANGELOG.md
```

Then read the diffs that matter, not just the stat. Build a list of changes a user could see. For each one, name the website files it touches:

| Changed in espx | Update in espx.dev |
| --- | --- |
| `crates/espx-desktop` (views, labels, shortcuts, settings, layout) | `content/docs/desktop/*.mdx`, `content/docs/quick-start.mdx`, the screenshots and recordings (step 2), and the home page's drawing in `src/components/illustrations/desktop-window/` when the window's layout changed |
| `crates/espx-cli` (commands, flags, output) | `content/docs/cli/*.mdx`, the flag tables in `cli/commands.mdx`, and `src/content/landing.ts` if the landing quotes it |
| `crates/espx-mcp` (tools, resources, prompts, policy) | `content/docs/agents/*.mdx`, plus the tool count and names in `worker/skill.ts` and in `plugins/docs-markdown.ts` ("When to use espx") |
| `schema/espx.json`, error codes, exit codes | `content/docs/reference/events.mdx` and `exit-codes.mdx` |
| `espx.toml`, `desktop.toml` keys | `content/docs/reference/configuration.mdx` and `desktop/settings.mdx` |
| chips or boards | `content/docs/reference/chips.mdx` and the landing's chip picker data |
| install, update or release behavior | `installation.mdx`, `updating.mdx`, `reference/release-api.mdx`, `public/install.sh` (a fixed contract, so check its tests) |

Report the list to the user before you edit anything. If nothing user-visible changed, say so and stop.

## 2. Re-shoot the desktop app when its UI changed

The screenshots are listed in `src/content/desktop-media.ts`. Each one is `public/media/desktop/<name>-light.webp` and `-dark.webp`. Re-shoot only the screens whose UI changed, always in both themes and at the same window size: 1000×680 points, captured at 2x. Use a real board and the `blinky` project, running.

- Window id: `CGWindowListCopyWindowInfo` filtered on owner `espx`. Capture it with `screencapture -x -o -l <id> out.png`, and drive the app with `cliclick`.
- Theme: set Mode in Settings > Appearance to Light, then to Dark. The status bar's toggle cycles through System, and System follows macOS, which may be dark in the evening.
- Encode with `cwebp -q 82 -alpha_q 100 -m 6`. Open every image and check its theme, focus and content before you keep it.
- Recordings: `screencapture -v -V 18 -R <window rect>` while you press Run, then `ffmpeg -ss 1.6 -t 11.5 -vf scale=1500:-2,fps=30 -c:v libx264 -crf 26 -movflags +faststart -an`. Take the first frame as the poster, `<name>-video-<scheme>.webp`.
- A new screen also needs an entry in `desktop-media.ts`, with its alt text.

## 3. Write

Edit the docs with the unslop skill loaded: plain, short, active sentences, and no em dashes. Change only what the release changed, and keep every anchor that another page links to.

## 4. Verify

In `~/personal/espx.dev`, `pnpm check` and `pnpm build` must both pass. Then grep the built `dist/client/**/*.md` for the old label or flag names you replaced. Hand back a list of every file you changed and any screen you could not re-shoot.
