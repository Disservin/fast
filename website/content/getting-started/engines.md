# Engines & profiles

## Add an engine

Open **Settings › Engines**, then:

- **Download engine** installs an engine from the catalog. Downloading needs internet access;
  installed engines run offline.
- **Add from file** adds a local UCI executable.

The catalog offers:

| Engine        | Platforms               | Notes                                                       |
| ------------- | ----------------------- | ----------------------------------------------------------- |
| **Stockfish** | Windows, macOS, Linux   | Strong analysis and play. Picks the build for your CPU.     |
| **Lc0**       | Windows                 | Leela Chess Zero, a neural-network engine, with its network |
| **Maia**      | Windows                 | Plays like a human of a set rating, from 1100 to 1900       |
| **Berserk**   | Windows                 | A strong NNUE engine, with its network                      |

Maia is Lc0 with the Maia networks. It plays one node per move, as its authors intend, so it
shows only its chosen move, not a long line. Choose its rating with the **WeightsFile**
option: `maia-1500.pb.gz` is the default, and `maia-1100.pb.gz` to `maia-1900.pb.gz` are
installed with it.

## Run several engines

Several engines can run side by side. To run one binary with two setups (for example Lc0 with
BT2 and Lc0 with Maia), click **Duplicate** and give each entry its own options.

## Options and profiles

- **Options** are read from the engine and laid out in a compact grid. Every UCI option type is
  supported.
- **Profiles** save a whole set of options so you can switch between them in one click.
- The engine's `UCI_EngineAbout` text is shown as its description.

## Engine picture

Click the icon to choose a picture. If you don't, Fast looks next to the binary for an image
named after it, `logo.*` or `icon.*`, and otherwise shows a rook.

## Debug output

**Debug** sends `debug on` and opens a window that follows the engine's raw output. You can also
open that window from:

- **Engine › Engine output window**
- **Window** in the Log panel
