# OSC 66 text sizing

Zellij parses Kitty text sizing inside terminal panes. It reserves the cells in
its own grid and emits OSC 66 when rendering to an opted-in ANSI client. It does
not forward arbitrary escape sequences. Each attached client can opt in separately.

## Enable on a supported terminal

Set `ZELLIJ_OSC66=1` **before starting or attaching the client**, not inside a
pane. Use a client and server built with this change. For example, in kterm:

```powershell
$env:ZELLIJ_OSC66 = '1'
zellij --session sizing-demo
```

Inside a pane:

```powershell
$e = [char]27
[Console]::Write("$e]66;s=2;큰 제목`a  Normal`r`n`r`n")
[Console]::Write("$e]66;w=1:n=1:d=2;ab`a`r`n")
```

On Unix, start with `ZELLIJ_OSC66=1 zellij` and try
`printf '\033]66;s=2;Heading\007\r\n\r\n'` inside the pane.

`TERM_PROGRAM=kterm` also enables output unless overridden. `TERM=xterm-256color`
alone is not a capability signal. Set `ZELLIJ_OSC66=0` to force plain text.
An unsupported terminal may discard the text if forced on. Windows also needs
a ConPTY provider that preserves OSC 66 on the way into Zellij; see
[Windows ConPTY](windows-conpty.md).

## Behavior and limits

- Syntax: `ESC ] 66 ; metadata ; UTF-8 text BEL` or terminate with `ESC \\`.
  Separate metadata fields with `:`. `s` scales by 1–7. `w` specifies the
  unscaled width of the entire field (1–7; 0 means automatic). `n` and `d`
  specify a fraction (`0 < n < d <= 15`), and `h` and `v` select alignment
  (0–2). Metadata is limited to 128 bytes and text to 4096 bytes. Control
  characters, invalid UTF-8 and unknown fields are rejected.
- Without `w`, width is computed for each grapheme. The cursor stays on the
  top row. Advance by the heading height before printing the next line.
- Plain-text clients, structured frames and partially obscured blocks use
  ordinary glyphs within the reserved width. Packed text too wide for this
  fallback is clipped. Copy uses the original text, not the OSC wrapper.
- Complete blocks in the primary viewport reflow on resize. Extremely narrow
  panes may use a smaller explicit width or plain text. Rows containing other
  content in a continuation area are not reconstructed as a clean heading.
  Alternate-screen applications remain responsible for repainting on resize.

## Tests

`cargo test -p zellij-server --lib osc66` runs the portable cases. On Windows,
`cargo test -p zellij-server --lib osc66_powershell -- --ignored` also checks
whether a real PowerShell child can transmit OSC 66 through the selected ConPTY
provider. The latter does not check the host's font renderer.
