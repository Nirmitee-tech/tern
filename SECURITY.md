# Security

Tern runs shells and reads files on your computer, so security problems matter. If you find one, please don't open a
public issue: report it privately through **Security → Report a vulnerability** on the GitHub repository. You'll get
a reply as soon as possible, and credit when the fix is released, unless you'd rather not.

One thing to know: Tern listens on a local socket in its data folder (`~/Library/Application Support/Tern/tern.sock`,
readable only by you). Normally it accepts only "open this file", used by the `tern` command. The test commands
(typing, reading the screen) work only when Tern is started with `TERN_TEST=1`.
