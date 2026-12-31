# Updating the documentation

The RPi-Monitor documentation is written in Markdown and built with
[mdBook](https://rust-lang.github.io/mdBook/). The source files are stored in
`docs/user_manual/`, and `docs/user_manual/SUMMARY.md` defines the table of
contents.

## Install mdBook

mdBook is distributed as a Rust application. Install Rust and Cargo with
[rustup](https://rustup.rs/) first:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Restart the terminal, or load Cargo into the current shell:

```bash
source "$HOME/.cargo/env"
```

Then install mdBook:

```bash
cargo install mdbook --locked
```

Verify the installation with:

```bash
mdbook --version
```

## Preview changes while editing

Start the documentation server from the repository root:

```bash
mdbook serve docs --open
```

The `--open` option opens the documentation in the default web browser. The
server is available at `http://localhost:3000` by default.

`mdbook serve` watches the source files and rebuilds the book automatically
whenever a Markdown file or the configuration changes. Reload the browser page
if necessary. Press `Ctrl+C` to stop the server.

To preview changes without opening a browser automatically, omit `--open`:

```bash
mdbook serve docs
```

The hostname and port can be changed with `--hostname` and `--port`:

```bash
mdbook serve docs --hostname 127.0.0.1 --port 8080
```

## Edit the documentation

Edit the relevant Markdown files in `docs/user_manual/`. Add a new chapter by:

1. creating a Markdown file in `docs/user_manual/`;
2. adding it to `docs/user_manual/SUMMARY.md`;
3. previewing it with `mdbook serve docs`;
4. building the complete book before submitting a pull request.

Use relative links between documentation pages. Keep the `SUMMARY.md` entry
pointing to the exact relative path of the chapter.

