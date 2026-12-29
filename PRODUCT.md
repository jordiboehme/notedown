# The Notedown app

This file says what the Mac app is for, so that its screens fit together. How it looks is in
[DESIGN.md](DESIGN.md).

## Who it is for

People who write by hand on a Supernote and use a Mac. They want their notes as text and they want to
keep them on their own machine. Many of them also work with an AI agent that reads the notes.

Most of the time they do not look at the app at all. They write, the Supernote syncs, and the text is
there.

## What it does

- It runs the server the Supernote syncs with, and it reads the handwriting on the Mac.
- It shows the notes: the pages and the text side by side.
- It shows the files on the Supernote and moves files there and back.
- It gives the text to an agent.
- It helps with the setup, without the terminal.

It does not change what I wrote. Notes are written on the Supernote.

## How it behaves

1. **It stays out of my way.** It sits in the menu bar. When all is fine it says so in one line.
2. **It says what is wrong and what helps.** Plain words and one button that does it. No codes, no
   guessing.
3. **It is quiet.** With all windows closed it draws nothing and uses almost no power.
4. **My notes stay mine.** Everything runs on my own machine. There is no telemetry. The app never puts
   the text of a note into a log.
5. **Nothing gets lost.** It asks before something would be gone, and deleted files go to the recycle
   bin first.

## How it talks

- Short sentences and everyday words.
- It says what happened and what comes next.
- A button says what it does: "Try Again", "Open Library".
- No jokes in errors.
- No em dash.

## For everyone

- Every control works with the keyboard and shows where the focus is.
- VoiceOver reads the names and the states.
- Text has a contrast of at least 4.5 to 1.
- A state is never told by colour alone.
- Light, dark and less motion follow the settings of macOS.

## What it is not

- It is not a place to edit notes.
- It is not a cloud. It is not made by Ratta or Supernote.
- It is for the Mac only. The server also runs on Linux, without the app.
