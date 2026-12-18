# Arca Max chat interactions

Historical design notes for the former Swift Mac prototype. For current
desktop behavior, see the [desktop guide](../../apps/desktop/AGENTS.md).

## Keep the conversation usable

A task runs in its own card. The composer stays available while work is
in progress. The compact view shows elapsed time and recent steps. Expand
the timeline to inspect an earlier step without leaving the conversation.

## Show what happened

- A listening card shows the audio level, elapsed time and transcript.
- A worker card shows the last few steps and whether work is still running.
- A file card shows the document name, folder and an explicit open action.
  Creating a file does not establish that it was shared.

## Make state readable without motion

The character reflects waiting, working, listening and completion. The
card carries the same information in text. Reduce Motion disables the
character clock and spring transitions. Use the warm accent for activity
and keep timestamps legible against both bubble colors.
