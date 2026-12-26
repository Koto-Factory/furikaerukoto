# 0030. The window can delete a clip permanently

- **Status:** Accepted
- **Date:** 2026-12-26
- **Issue:** #134
- **Amends:** 0009 (the window's file operations)

## Context

ADR 0009 gives the window two file operations on clips: rename and move to
trash. A trashed clip keeps using disk space until the trash is emptied, and
clips are large. Daniel wants to delete a clip for good from the library.

## Decision

- The window may also delete a clip permanently, only after the user
  confirms it for that clip. Trash stays the default.
- The confirmation names the clip and says that it can't be undone.
  "cancel" has the focus at first.
- There is no keyboard shortcut for it. Delete still moves to the trash.
- It removes the one file the user confirmed, never a folder.

As with the trash, this needs no D-Bus API and no daemon.

## Consequences

- Space is free at once, without a detour through the file manager.
- A clip can be lost for good from within the app. The confirmation is the
  only protection; there is no undo.
- Deleting races with other programs as rename and trash do: a file that has
  vanished meanwhile is reported as an error.
