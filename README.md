# rbxcompare

See what changed between two Roblox place or model files, without opening Studio.

```
> rbxcompare old.rbxl new.rbxl
+ Workspace.Map.Bridge (Model, 14 inside)
~ ServerScriptService.Main (Script)
    Source, line 2:
        two
        three
      - four
      + FOUR
        five
~ Workspace.Baseplate (Part)
    Color3uint8: rgb(99, 95, 98) -> rgb(91, 91, 91)
    size: 512, 20, 512 -> 2048, 16, 2048
15 added, 0 removed, 2 changed
```

- Shows added, removed, changed, renamed and moved instances
- Shows script changes line by line
- Reads attributes and tags
- Ignores ids that Studio changes by itself
- Works offline and never changes your files

## Install

Download `rbxcompare.exe` from the Releases page, if there is one yet. To build it yourself, install [Rust](https://rustup.rs) and run this in the project folder:

```
cargo install --path .
```

## Use

```
rbxcompare old.rbxl new.rbxl
```

| Option | What it does |
| --- | --- |
| `-s`, `--summary` | Only lists what changed, without values or script lines |
| `-a`, `--all` | Also compares ids that Studio manages itself |
| `--no-color` | Plain text output |

The exit code is 0 if nothing changed, 1 if something did, and 2 if there was a problem.

## How it decides two instances are the same

Newer Studio versions save a `UniqueId` for each instance, so rbxcompare can follow it when you rename or move it. When there is no matching id, it looks for the same class and name in the same place in the tree. In that case a renamed instance shows up as one removed and one added.

## Speed

Comparing a 7.9 MB place with 60,950 instances against itself took about 0.6 seconds on a 2-core 2.1 GHz server. That's one file on one machine, so your times will differ.

## Limits

- Reads `.rbxl` and `.rbxm`. For `.rbxlx` or `.rbxmx`, save as the binary format in Studio first.
- Property names are the ones Roblox saves, so a part's size is `size` and its color is `Color3uint8`. Enums are shown as numbers.
- Terrain, meshes and other binary data are reported as changed, without details.
- If only one file saves a property, which often happens after a Studio update, it's listed in a note and not compared.

## Contributing

Bug reports and pull requests are welcome. Run the tests with `cargo test`. If a file doesn't open, please say which Studio version saved it.

The file reader follows the [Roblox binary format documentation](https://dom.rojo.space/binary.html) from the rbx-dom project.

## License

MIT
