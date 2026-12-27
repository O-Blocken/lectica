# AI assistants (MCP)

`lectica-mcp` is a small program that lets an AI assistant on your own computer read what Lectica
has synced: your schedule, changes, exams, assignments and homework, and, if you allow it, absence
and grades. It speaks the [Model Context Protocol](https://modelcontextprotocol.io) (MCP).

> Status: not released. The installers and packages do not contain `lectica-mcp` yet, so it has to
> be built from source.

## What it can and cannot do

- **It only reads.** It cannot change anything, hand in work or start a sync. It opens Lectica's
  database read-only, and never touches your login or contacts Studica.
- **It is off until you turn it on** under **Settings > AI assistants**. Absence and grades have
  their own switches. A switch takes effect at the next question, without restarting anything.
- **What it reads can leave your computer.** Lectica sends nothing itself, but most assistants run
  on a company's servers, and your data goes there when the assistant uses it. Check that company's
  terms before you turn this on.
- **It leaves out** teachers' names and initials, and their comments on grades. Lesson notes and
  homework are passed on as written, so a name inside one is not removed.
- **It is as fresh as Lectica's last sync.** Each answer says when that was. Keep Lectica running
  to keep it current. The schedule covers about four weeks back and eight weeks ahead.

Turning access off, or signing out of Lectica, stops new answers. It does not delete what an
assistant has already received.

## Setting it up

Build it with `cargo build --release -p lectica-mcp`. The program is then
`target/release/lectica-mcp` (`lectica-mcp.exe` on Windows).

Add it as a local (stdio) server in your AI app, with the full path to the program and no
arguments. Apps that use an `mcpServers` configuration file take:

```json
{
  "mcpServers": {
    "lectica": { "command": "/full/path/to/lectica-mcp" }
  }
}
```

Assistants that only run on a phone or in a browser cannot start a local program and do not work.

To try it with made-up data, run Lectica once with `LECTICA_DEMO=1`, turn on access in its
settings, and give the server the same variable (`"env": { "LECTICA_DEMO": "1" }`).

## Tools

| Tool | Returns | Needs |
| --- | --- | --- |
| `get_schedule` | Lessons and school events for up to 92 days (the next seven by default), and which days are not synced | Main switch |
| `get_schedule_changes` | The latest cancelled, moved and added lessons, and new rooms, teachers and notes | Main switch |
| `get_exams` | Published exams and internal tests for the coming year | Main switch |
| `get_assignments` | Open assignments with deadline and status, or all of them | Main switch; grades only with the grades switch |
| `get_homework` | Open homework from today on, or all of it | Main switch |
| `get_absence` | Absence in total and per subject | Absence switch |
| `get_grades` | Grades per subject | Grades switch |

## Design decisions

- **Stdio, not a local web server.** Nothing listens on a port, so no other program or web page
  can reach the data through it.
- **Read-only is enforced by SQLite**, not only by the tool list
  (`studica_core::Cache::open_read_only`). The connection is opened and closed for each question,
  so it does not hold up the clean-up when you sign out.
- **Text written by others is untrusted.** A lesson note could contain instructions aimed at an
  assistant. The server tells the assistant to treat such text as information only, which lowers
  the risk but cannot remove it. It is the main reason the server has no tools that act.
- **An assistant must never hand in work on its own.** If handing in is added later, the student
  confirms it in Lectica.
