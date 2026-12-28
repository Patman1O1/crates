<div>
<picture>
    <img alt="crates.io logo" src="https://raw.githubusercontent.com/patman1o1/cargo/main/.github/cargo-io.png" width="25%">
</picture>
</div>

# Crates

My personal Rust crates index.


## Use a crate from this index

Add the index to `.cargo/config.toml` in your project, or to `~/.cargo/config.toml` for all projects:

```toml
[registries]
crates = { index = "sparse+https://Patman1O1.github.io/crates/" }
```

Then name it in `Cargo.toml`:

```toml
[dependencies]
my-crate = { version = "0.1", registry = "crates" }
```

The `sparse+https` address needs GitHub Pages, published from the root of `main`.

## Release a crate

`cargo publish` does not work with a static index. Use the script instead:

```sh
python3 scripts/add_release.py path/to/my-crate
git add packages <index file it printed>
git commit -m "Release my-crate 0.1.0"
```

The release is live once the commit is on `main`. To yank a version, change `"yanked":false` to `"yanked":true` on its line in the index file.

## Update every branch

After `main` changes, bring the changes to all the other branches:

```sh
python3 scripts/sync_branches.py --dry-run
python3 scripts/sync_branches.py
```

Branches that conflict with `main` are skipped and listed.

## Layout

| Path | Contents |
| --- | --- |
| `config.json` | Tells Cargo where to download crates |
| `packages/` | The packaged `.crate` files |
| `1/`, `2/`, `3/`, `ab/cd/` | Index files, one JSON line per version |
