# Architecture

## Crates

| Crate | Depends on GPUI | Responsibility |
| --- | --- | --- |
| `chess_core` | no | Game tree (mainline, variations, NAGs, comments), PGN in/out, notation, opening table |
| `engine` | no | UCI parser, supervised engine processes, analysis events |
| `db` | no | One SQLite file per database, streaming PGN import, filters, position search, editing and deleting games, copying a database or games between databases, notes, the puzzle collection |
| `trainer` | no | Repertoire tree, SM-2 scheduler, leak and gap detection, puzzles (Lichess CSV format, solver, Glicko-2 rating) |
| `ui` | yes | Design tokens and shared views: `BoardView`, scoresheet, timeline, buttons |
| `fast` (`crates/app`) | yes | Window, routing, shortcuts, screens, configuration, demo mode |

The four domain crates are pure and unit-tested, including a fake UCI engine for process tests
(`crates/engine/tests`).

## Release packaging

`.github/workflows/release.yml` is started manually and builds native executables on
Linux, Windows and both Mac architectures. Once all package jobs pass it creates a
`v` tag from the workspace version and publishes the GitHub release. `scripts/package_release.py` stages
the executable, icons and license notices, invokes native packaging tools and
writes SHA-256 checksums. Linux uses dpkg-shlibdeps for Debian dependencies and
linuxdeploy for AppImage library bundling; Windows uses `packaging/windows.iss`
with Inno Setup; macOS creates an ad-hoc signed app bundle and DMG with Apple's
tools. Packaging does not include chess engines or modify user profiles.
See `packaging/README.md` for release steps and validation.

The app build script embeds `assets/app/fast.ico` through `fast.rc` in Windows
executables, including plain CI downloads. The installer uses the same icon.
Windows release builds use the GUI subsystem so opening Fast does not create a
console; debug builds retain the console for development logs.

`app_update.rs` exposes the Cargo package version in Settings › General and
checks the latest stable release of `Disservin/fast` only on user request.
Settings runs release requests, bounded downloads, SHA-256 verification and
installation work in `cx.background_spawn`. Asset URLs must match the official
release and checksums come from its `SHA256SUMS.txt`. AppImage updates use an
atomic replacement in the installation directory and keep a `.previous` backup.
Other installations open the verified Windows installer, Mac DMG or Debian
package through the platform. The user finishes installation and restarts Fast;
the updater does not stop active engines or modify user data. It never downloads
drafts or prereleases and does not check automatically at startup.

## Pinned dependencies

`gpui-component` is pinned to a git rev. That rev builds against the `gpui-pre` 0.3.15 snapshot of
Zed's crates from crates.io, so `gpui` and `gpui_platform` use that exact snapshot rather than
a separate Zed git rev, which would give two incompatible copies of GPUI. Bump them together.

## State and data flow

- `AppModel` (`Entity`) holds configuration, the database list, the repertoire, notes, toasts and
  the engine manager. Screens read it and subscribe to `ModelEvent`.
- Each screen is a `Render` struct holding an `Entity<BoardView>` and its own state. Boards report
  moves through `BoardEvent`; they never change a game themselves.
- `Workspace` routes between screens and owns global shortcuts. Its key context is dropped while
  a text field has focus, so typing never triggers shortcuts.

## Module layout

Each screen is a root file and a folder of the same name. The root file (`screens/database.rs`)
holds the screen's state struct, its constructor, its `Render` impl and the module list. Each file
in the folder (`screens/database/filters.rs`, `import.rs`, `table.rs` and so on) adds an
`impl DatabaseScreen` block for one concern and starts with `use super::*;`. The root file
imports the items its submodules share, so siblings reach each other through it. Tests sit in
the file whose code they cover. The shell follows the same pattern (`shell.rs` and `shell/`:
actions, tabs, tab bar, session, top bar, window chrome).
The Analyse search-limit controls live in `screens/analyse/panels/limit.rs`, with their own
input state and subscriptions to keep the value and Infinite toggle in sync.
Large modules outside the screens are split the same way: `ui::board` (arrows, input, moves,
pieces, render), `ui::widgets` (buttons, inputs, dialogs, ext), `fastchess` (files, setup,
command, output, process), `live` (cache, engines, search) and `demo` (games, repertoire,
engines).

Code shared across screens lives outside them:

- `ui::widgets`: `btn`, `stepper`, `sort_heading`, `dialog`, `panel_header`, `segmented`, `tab_group`,
  `check`, `meter` and the other design-system controls. `Listen` turns a view handle into
  widget handlers (`this.listen(|screen, window, cx| ...)`), and `StyleExt::text_as` sets text
  size and colour together.
- `controls.rs`: styled inputs, time and clock inputs, `toggle` (a checkbox bound to a
  setting), `choice` (a segmented control bound to a setting) and `Rename`, the inline
  rename field used by tabs and databases.
- `event_reader.rs`: `spawn_batched`, the loop that takes engine or test-suite events off a
  channel in batches and applies them to a view, `spawn_job`, which runs one piece of work
  on a background thread and hands its result to the view, and `spawn_with_progress`, which
  runs a download on a background thread and shows its progress messages.
- `model.rs`: `ToastExt` and `ConfigExt` show a toast or change and save the settings through
  a handle to the model.
- `format.rs`: counts, byte sizes, durations and the current time.
- `review.rs`: engine review of stored games (accuracy and findings), used by Database,
  Analyse and Puzzles. It has no GPUI code.
- `puzzle_sources.rs`: downloads or imports the Lichess puzzle file and makes puzzle sets
  from the mistakes in a database's reviewed games. It has no GPUI code.
- `puzzle_check.rs`: checks with an engine that a puzzle position has one clearly best
  move. It has no GPUI code.

## Copying games between databases

`Database::copy_games_from` attaches the source file to the target's connection and copies
game rows, annotations and engine reviews in batches of 10,000, one transaction each, so
Cancel keeps the finished batches. Copies get ids above the target's
`position_index_through` mark, even after its last games were deleted, so the copied
positions are left to the background position index update that follows the database
re-scan. The structure index, when the target has one, is written with each batch. The
Database screen runs the copy in `cx.background_spawn` with progress and Cancel in the
job strip; moving deletes the copied games from the source afterwards, and a merge
can remove the source database once it is complete.

## Window decorations

The window asks for native decorations. Some Wayland compositors, including WSLg, decline, and
GPUI then reports `Decorations::Client`. `Workspace` responds by adding minimize, maximize and
close to the top bar, making its empty area drag the window, and placing resize strips on
the edges. `--client-decorations` forces the controls on, to test them elsewhere.

On Windows the system title bar is hidden (`appears_transparent`) and the top bar takes its
place, so the drawn menus share a line with minimize, maximize and close. Those controls and the
empty bar are marked with `window_control_area`, so Windows itself handles them: dragging,
double-click to maximize, snapping and Snap Layouts. Everything clickable in the bar uses
`occlude()`, because a click on the drag area would otherwise go to the system caption.

On macOS the title bar is transparent with its title hidden, and the top bar extends under
it. The traffic lights are moved into the top bar (`TRAFFIC_LIGHTS_AT`), centred at its left
end, and the bar's content starts after them except in full screen, where macOS hides them.
The empty bar drags the window with `start_window_move`, and a double click runs
`titlebar_double_click`, which zooms or minimizes as set in System Settings.

## Live engine options

`EngineHandle::set_option` is safe during a search. The supervisor sends `stop`, waits for
`bestmove`, applies the option, then resumes the same search, so UCI's rule that options are
only set while idle always holds. Each handle also keeps a bounded `EngineLog` of stdin, stdout
and stderr, which outlives the process so a crash can still be read.

## Sound

Classic (the default for new profiles) uses real wooden-board recordings by el_boss,
released under CC0. MP3 originals, source links and the license are in `assets/sounds/classic`.
`scripts/prepare_chess_sounds.py` converts them to embedded mono 44.1 kHz PCM; playback
needs no decoder, external files or network. Classic plays placement/capture recordings,
two placements for castling and a board-reset recording at game end, without electronic
check tones. Existing saved sound choices remain selectable; Classic is available in Settings.

Futuristic, NES, Piano and SFX are Lichess' free sound sets by Enigmahack (AGPL-3.0-or-later),
kept with their MP3 originals in `assets/sounds/lichess` and converted by the same script.
They play Lichess' move, capture and check sounds, the move sound for castling and the
notify sound at game end.

Wood, Soft, Click, Bell, Deep wood and Thud remain as optional synthesized profiles.
Previews and saved volume apply to every profile. PCM loading, synthesis and playback run
on the sound thread with a bounded request queue. The output device opens there on first
use, because its stream cannot move between threads on every platform; unavailable audio
is skipped without blocking the UI.

## UCI protocol

- Settings probes allow 60 seconds for first launch, stop the probe process on success or
  failure, and report recent engine output on failure. Catalog retries reuse installed files.
- `uci`, then the saved options once `uciok` arrives.
- Before a search, whenever options or `ucinewgame` were sent since the last `readyok`
  (always, before the first one), the supervisor sends `isready` and holds `position`/`go`
  until `readyok`, so an engine loading a network or resizing its hash can finish first.
- Each `SearchRequest` names its game. A search from a different game is preceded by
  `ucinewgame` (and so by `isready`). Analyse bumps the game when it loads another one, Play
  starts a process per game, and batch review uses the database game id.
- Batch review starts as many processes of the review engine as `config.review_engines`
  (set by the "Engines at once" stepper), each on its own `background_spawn` worker with its
  own database connection. Threads and Hash come from `config.review_threads` and
  `config.review_hash_mb` instead of the engine's analysis options, and MultiPV is 1. The
  workers take the next game from a shared atomic index, and an error in one cancels the
  rest. Each worker writes its place in its current game to a shared list, so the job's
  fraction counts partly reviewed games. A failure returns the worker's `EngineLog`, and the job strip keeps the
  error with a button that opens that log in a `DebugWindow` until it is dismissed.
- The standard initial position is sent as `position startpos`, other starts as
  `position fen`, with the moves after `moves`.
- Analysis engines that offer `UCI_AnalyseMode` get it set to `true`.
- `info` lines are read field by field in any order. Unknown fields (newer protocol
  extensions, engine-specific ones) are skipped up to the next known field, the PV ends
  at the first token that is not a UCI move, decimals are rounded, and a field that
  cannot be read is dropped instead of the line. A line without a PV that still carries
  nodes, speed, time, hash use or tablebase hits is search progress: it arrives with an
  empty `pv`, and Analyse merges its numbers into the last line of that `multipv`. Only a
  line with neither is ignored. If a search ends without any line that has a PV (Maia
  at one node reports only a score), the supervisor sends its last first-line report
  again with the `bestmove` move as the PV, just before `BestMove`.

## Engine tournaments

The optional Tournament tab (opened from the new-tab menu, or `--screen tournament`) runs
engine matches with fastchess. fastchess is not bundled: the pinned release in
`fastchess.rs` is downloaded on first use into `<data>/tools/fastchess/<version>/`, verified by
SHA-256 like catalog engines, or the user points Fast at their own executable
(`fastchess_path` in the config). A tournament comes from the form, a pasted command line or a
pasted `config.json`, and runs in its own folder, `<data>/tournaments/<id>/`, with `games.pgn`
and `config.json`. Fast reads fastchess's human-readable stdout on two reader threads. Stop
sends SIGINT on Unix, so fastchess saves its config and Continue resumes with
`-config file=…`; on Windows it ends fastchess and its engines, and the last autosave counts.

fastchess must not outlive Fast, even when Fast crashes or is killed (`process_guard.rs`). On
Unix, Fast starts fastchess through a guard, its own binary run as
`fast --fastchess-guard <fastchess> …`, and keeps the guard's stdin open. When Fast dies the
guard reads end-of-file and sends fastchess SIGINT, so it saves its config as on Stop; the
guard also forwards SIGINT/SIGTERM/SIGHUP, kills fastchess on SIGUSR2 (a second Stop), and
exits with fastchess's status. On Linux fastchess additionally gets SIGINT if the guard
itself dies. On Windows fastchess runs in a job object that kills it and its engines once
Fast's handle closes, which happens however Fast exits.

Live boards come from fastchess's `-events` stream. Fast checks each executable once by
running `fastchess -events file=- -version`, which builds without the stream reject, and then
adds `-events file=- info=true`: one JSON object per line for game starts, moves, throttled
engine output and game ends, with fastchess's game numbers, and `[GameId]` tags in the PGN
that "open this game" uses. The stdout reader thread passes event lines to `LiveGames`
(`tournament_live.rs`) instead of the UI, and the tab copies a snapshot into its boards at
most five times a second. Builds without `-events`, such as older releases, and
commands that set their own `-events` run without live boards. fastchess does not save the
event options into `config.json`. `docs/fastchess-integration.md` lists fastchess changes that
would replace the output parsing and other workarounds.

## Test positions

The optional Test positions tab (new-tab menu, or `--screen test-positions`) runs engines over
an EPD suite. `chess_core::epd` parses each line and keeps a reason for any that fail: bad FEN,
illegal position, a `bm`/`am` move that is not legal there, a bad `dm`. Lines that fail, or that
lack the operation the chosen goal checks (`bm`/`am` for best move, `dm` for mate), are shown in
red and never sent to an engine. `test_suite.rs` runs the rest on worker threads, each owning one
engine process with `MultiPV 1` and the tab's Hash and `SyzygyPath`. In parallel mode every engine
runs at once, split over N processes sharing a queue; otherwise one process runs, engine after
engine. Clearing the hash gives each position its own game id, so it gets `ucinewgame`, and
presses `Clear Hash` where the engine has it. Mate searches send `go mate N` with the limit as a
cap, and count a mate no longer than N.

## Kibitz engine

The Engines panel (`screens/analyse/engines_panel.rs`) lists every configured engine as one
row (on/off, colour, name, depth, speed and time, with nodes and hash in its tooltip) and the
engine's lines under it, in score order. Each line puts the evaluation, WDL and chessdb.cn's
score for its first move around a truncated inline PV with the first move emphasised.
Collapsed PV moves share the expanded line's hover board; the hovered line is held separately
from the selected candidate so other engines can be previewed without changing selection.
Expand selects the row and opens its full interactive PV and actions; Collapse hides them
again. Selecting a row emphasises its board arrow. The settings button in the header (or an
engine's own) opens that engine's Lines, Threads and Hash, the search limit with Infinite,
Search moves and Quality arrows. With Quality arrows off, each engine's best move is drawn in
the engine's colour (`board_header::engine_colour`) and the legend under the board names it.
The header's Add engine button uses Settings › Engines' file picker and registration flow.

With Settings › Analysis › Kibitz engine on, clicking a move in the selected candidate’s
inline PV no longer moves
the main analysis. Each Analyse tab owns a `Kibitz` (`kibitz.rs`): its own process of the
chosen engine (or the first analysis engine), started on first use with the engine's analysis
options plus `MultiPV 1` and the kibitz's Threads and Hash (1 and 16 MB by default), outside
the shared registry. It searches the previewed position (`go infinite`) and its best line is
shown in a Kibitz row under the line. While the preview lasts (`pv_kibitz`), `preview_moves` is
empty, so the main search, the table, explorer and online lookups stay on the game position;
the board shows the preview with the kibitz's best move as its only arrow. The previewed line
is a copy and the table's selection is held. The preview also retains its source row's
figures as a fallback when that move leaves the main engine's lines or remains only in
database results. Leaving the preview or the tab stops the kibitz; the process is
replaced when its engine, binary, threads or hash change, and quits when the tab closes.

## Analysis cache

`LiveAnalysis` keeps a `LineCache` of each engine's lines per position hash (Zobrist), so lines
survive navigation and transpositions share them. Restored lines are marked `cached` and stay
in `LiveEngine::lines` until the new search reaches their depth. The running search's own lines
are kept apart in `LiveEngine::fresh`, so the Engines panel shows its depth beside the cached
figures, and Replace cached analysis drops the saved record and the cache entry and shows `fresh`
at once without restarting the search. Changing an engine's options or configuration forgets
its entries; the cache starts over past 50,000 positions.

With `Config::remember_analysis` off (Settings › Analysis), `LiveAnalysis::search` restores
nothing, from the cache or `analysis.sqlite`, and finished lines are not saved to disk. They
still go into the `LineCache`, because the game review reads its best moves from there.

Each Analyse tab also keeps a `MoveCache` (`explorer.rs`) of its opening-tree answers, keyed by
database, position hash and player, holding the 512 most recent. Only answers missing from it
are queried, in one background task. Any `ModelEvent::Databases` (import, edit, delete, rename)
clears it. `explorer::pick_database` chooses the Explorer's database: the tab's
choice, the `DbGame` database, `config.explorer_default`, then `AppModel::reference_db()`.
The Explorer panel (`analyse/explorer_panel.rs`) shows these answers from one of three local
sources: the picked database, the user's own games, or the repertoire. The database and own
games list every recorded continuation in popularity order with game counts, White/draw/Black
result shares, the players' average rating (`MoveStat::avg_elo`, over games where both
ratings are known) and totals. Unfinished games stay separate from draws. Uncached queries
clear stale rows, show a loading state and report lookup errors without caching them;
clicking a move adds it to the analysed line and advances the board, and clicking a count
opens those games in the Database tab. When no game reaches the position, the panel says
after which move the game left named theory (`chess_core::classify_depth`) and whether the
position is in the repertoire, with buttons to go back to theory or add it.

The Database screen keeps one home for each kind of action:

- The bar across the top (`picker.rs`) switches between the Games and Databases views and
  holds the searchable database picker with Add database beside it, then Add games (a PGN
  file, Lichess or Chess.com, and updates of accounts linked to the shown database).
- The Databases view (`databases_view.rs`) compares every database in one sortable table:
  games, players, events, size and the state of the position and structure indexes. The
  figures (`catalog.rs`) are counted one database at a time on a background task and kept
  until a database's game count changes or its structure index is rebuilt. Beside the
  table, the selected database's panel holds its name, description and reference choice,
  and every action on it as a visible button: adding games, updating accounts, clean up,
  merge, duplicate, export, re-import, the structure index and remove.
- The results header (`table.rs`) shows the matching count, the Filters toggle and the
  Matching games menu (engine review, PGN export, copy or move, delete), which acts on
  the games the filter shows.
- The filter column (`filter_column.rs`, state in `filters.rs`) holds saved searches, the
  main filters, a Position section and folded More filters. The Position section takes a
  FEN, filled by Use board or by a count clicked in the explorer, and matches games that
  reach it or share its pawns or material.

State is grouped by concern: `FilterForm` (the fields and the `Filter` they make),
`GameList` (`results.rs`: ids, paged rows, order, selection), `Preview`, `Jobs` and one
`Option<Dialog>` (`dialogs.rs`), so at most one dialog is open. Long tasks (import,
download, new database, copy, structure index, review) register in `Jobs` (`jobs.rs`)
with the databases they write to. A task that would write to a database another job is
writing to waits, and only one review runs at a time. Every job shows as a row in one
strip above the table with its progress, Cancel and, for reviews, Pause; the app-wide
position index update shares the strip. Closing the tab cancels its jobs. Quick changes
(rename, delete, move, edit, clean up) go through `DatabaseScreen::change_database`,
which runs the change on a background task and re-reads the database list. On windows
narrower than 1320px the filter column and the preview take turns beside the table.
File selection first uses GPUI's platform-native picker. If the Linux desktop portal
is unavailable, `file_dialog.rs` runs a native alternative on a background worker:
Windows common dialogs through PowerShell under WSL (with `wslpath` conversion), or
Zenity/KDialog on Linux. Cancel returns no paths. The typed-path fallback is used only
when native alternatives fail; open, save, folder and multi-file requests share this flow.
Database exports use `model::save_pgn`: Save As suggests a portable filename from the
collection name and lets the user choose the folder and filename.
The Windows fallback uses a PGN file filter and confirms overwrites.

The database panel saves the description in SQLite `meta` when its field loses focus,
and the reference choice in `config.explorer_default`. Clean up (`maintenance.rs`) merges exact player names and finds duplicate or empty
games on background workers, then asks through the usual delete confirmation; duplicates
with different annotations remain distinct. `Database::export_pgn` writes exports to a
`.part` file and renames it when complete, and refuses to overwrite the database itself;
Export all games ignores the table's filters.
`database_sources.rs` installs local PGN, gzip, zstd, ZIP and 7z archives and consistent
read-only snapshots of Fast SQLite files. Web installation fetches an explicit HTTPS URL
or a file from `public_databases.rs`, which reads the download listings of TWIC, Lichess
Elite, Lichess broadcasts, PGN Mentor, TCEC and CCRL 40/15 only after the user picks one
of them in Add database › Web. Streaming downloads and imports
report progress (with a fraction of the download, or of the file read) and accept
cancellation; only a complete checkpointed temporary
database is published to the database directory. Normal use stays offline until an
installation is requested. `AppModel::remove_database` serves both Settings and the
Database menu, preserving removed files in the recoverable `removed` folder.

## Online lookups

`online.rs` queries the ChessTB Explorer tablebase (`POST /probe`, up to 8 pieces) and
chessdb.cn (`queryall`) with blocking `ureq` calls on background tasks. Analyse's Online toggle
in the Engines panel is the only caller and sends nothing while off; the results show in the
lines' Cloud column and the panel's footer. Lookups wait 300 ms so quick navigation only
queries where it stops, results are cached per FEN for the session, and clicking a move plays it.

`game_download.rs` downloads a player's games, only after the user clicks Download games or
Update. It sends the username and a `since` time and nothing else, with the User-Agent
`Fast chess app (github.com/Disservin/fast)`.

- **Lichess:** `GET /api/games/user/{name}` with `Accept: application/x-chess-pgn`,
  `sort=dateAsc`, `clocks`, `evals`, `opening` and `since`. The streamed body is the `Read`
  passed to `db::import_games`, so progress and Cancel work as for a file. Oldest-first order
  means the newest committed game is always safe to resume from.
- **Chess.com:** `GET /pub/player/{name}/games/archives`, then each month's `/pgn` one at a
  time, from the month of the last game on. Only archive links on the API host are followed.
- The dialog enters Connecting immediately. Worker events distinguish fetching the archive
  list, receiving games and saving them, before the first import batch has committed. Both
  dialog and banner acknowledge Cancel immediately while an outstanding request unwinds.
- An HTTP 429 waits 60 s with a countdown and retries once; 404 means no such user.
- Downloads import with `skip_known_urls`: a game whose Site or Link URL is already stored
  (the `games.site` column with a partial index) is counted as already there, not stored
  again. File imports keep every game.
- `config.accounts` remembers site, name, database and the newest game's start time, saved
  after every committed batch, so Update asks only for newer games. Account names are added to
  `config.player_aliases`, which My games, the opening tree, leak detection and the Player
  filter match together with `player_name`.

## Threads

The UI thread never blocks on engines or databases.

- **Engines:** every process has a supervisor thread that owns stdin and a reader thread. These are
  dedicated OS threads rather than GPUI background tasks because each one blocks for the engine's
  whole lifetime and would otherwise permanently occupy a pool worker. The app consumes events
  over async channels. `LiveAnalysis` coalesces them to at most 10 UI updates per second per engine.
- **Search cancellation:** the supervisor sends `stop`, discards output until the old `bestmove`,
  then starts the newest request. Stale lines cannot overwrite a new position's analysis.
- **Databases:** queries run in `cx.background_spawn` with a new connection per task. Dropping the
  task cancels a stale query's delivery. Import parses and replays games on its background
  thread while a scoped writer thread stores the previous batch; each batch of 10,000 games is
  one transaction, so readers keep working. The reading thread also works out each game's
  movetext, ECO and time class, so the writer, the bottleneck, only runs SQLite. Import stores
  games only; once they are all in (and listed), `import_games` calls
  `update_position_index`, reported through `ImportProgress::indexing`, so the index is built
  in a few large sorted batches instead of being kept in order game by game. After a cancel
  the app's background update finishes it. The import connection uses a 256 MB page cache
  and holds WAL checkpoints back until the end. A staged collection (`scratch_file`) is written without a journal, since a failed
  install deletes it. The app uses mimalloc as its allocator, since the system allocators
  slow down when one thread frees what another allocated.
  Import writes each game's full movetext (comments, NAGs and legal variations) to
  `games.annotated` while parsing, using a position stack per open variation; plain games keep
  it NULL. Only mainline moves go into `moves` and the position index. A variation with an
  illegal move is cut from the text and counted; an illegal mainline move skips the game. The
  source file is kept in `meta` for re-importing.
  The position index (`db::positions`) is the `position_index` table: one row per position
  and game, keyed `(hash, game_id)`, with the next move as a 16-bit code (from, to and
  promotion; the rook square for castling) that `moves_from` turns back into SAN against the
  queried position. A repeated position counts once per game. `meta.position_index_through`
  is the last game id indexed; `Database::update_position_index` replays later games from
  `games.moves` on several threads, one transaction per 50,000 games (rows sorted by hash, 64
  per statement), so it resumes after a cancel or crash. Explorer and position search fail with `PositionIndexUpdating` until the
  index holds every game. `PRAGMA user_version` is the file format: opening a version 0 file
  (the old `positions` table with SAN text and ply) sets it to 1 with an empty new index, and
  the old table is dropped once the update completes. `position_index.rs` in the app updates
  incomplete databases one at a time in the background at start-up and after each re-scan,
  shown on the Database screen with Cancel; a cancelled or failed one waits for the next start.
  Editing or deleting a game removes its position-index rows by recomputing its own hashes, so
  it never scans the whole index. A database's display name lives in its `meta`
  table; duplicating uses `VACUUM INTO`. Settings › Databases edits the aliases used
  by My games and leak detection. Removing a reference database checkpoints its WAL
  in a background task, moves the file into `databases/removed`, clears linked accounts
  and saved database preferences, then emits `ModelEvent::Databases`. My games is protected.
  Add database can create an empty
  database on a background task, reserving a unique file with `create_new`, then selecting
  it and opening the inline name editor.
- **Games table:** ids for the filter are loaded once and rows are paged on demand as
  `uniform_list` reveals them, so memory and render cost follow the viewport, not the row count.
  `Filter::sort` picks a fixed SQL expression per `SortKey` and always ends with `id` in the same
  direction; ascending `id` is file order. Dragging a row in file order (`db::order`) gives the
  game a REAL `ord` key between its neighbours and sets the `custom_order` meta flag; from then
  file order sorts by `COALESCE(ord, id)` through an expression index, and databases without the
  flag keep the plain `id` order. The sort is saved per database in
  `config.database_sorts`. With any filter set the sort column is written `+column`, so SQLite
  scans the table and sorts the matches instead of walking the sort index row by row (0.27 s
  against up to 5 s on a million games). Filters run 200 ms after the last change; while a
  query runs the old rows stay and a 2px bar shows.

## Rendering cost

Profiling a full redraw at 1440×900 under llvmpipe puts about 97% of frame time in rasterization
and about 2% in Fast's code, and every screen costs about the same. Views should still avoid
needless frames: the board positions pieces proportionally so a resize needs only one draw.

## Files

- Config: `<config dir>/fast/config.toml`, including per-engine options re-applied at launch.
- Data: `<data dir>/fast/{databases/*.sqlite, repertoire.json, notes.sqlite, puzzles.sqlite}`.
  Backups leave out `puzzles.sqlite`: the Lichess puzzles can be downloaded again, and the
  file is over a gigabyte with them.
- Demo mode uses `fast-demo` instead and is regenerated if its stamp file is missing.

## Known limits

- **WSLg frame rate:** measured at 25–28 fps at 1440×900, including through an RTX 4090 via Mesa's
  D3D12 driver, so a faster renderer does not lift it there.

- **Tablebases:** `SyzygyPath` is passed to engines, but there is no built-in WDL/DTZ badge, so
  local tablebase probing is not exposed in Analyse.

## Recoverable work and study

Profile and PGN replacement stages a file beside its destination, syncs it and atomically
replaces the destination. A `.previous` sibling retains the preceding version; config and
repertoire saves preserve only valid previous data and startup falls back to that version.
Config serialization, replacement and disk flushes run on `background_spawn` workers.
`ConfigWriter` serializes those writes; revision tokens skip stale queued snapshots and keep
an older completion from clearing the unsaved state of newer settings. Resize debounce also
invalidates the previous revision immediately. Shutdown awaits a save of the latest snapshot;
profile restore invalidates pending writes and shares the writer lock before replacing files.
Settings exposes storage paths, and a retry control only while a save has failed.
Settings › Data lists each kind of saved data with its files (`storage::STORES`) and
measures their disk use, and the size and free space of the drive holding them, in
`cx.background_spawn` whenever the page opens. A cancelled
PGN dialog does not mutate the game or its saved baseline.

The original Analyse/Play views use `game-recovery.json` and `play-recovery.json`;
additional document tabs use `recovery/analysis-<id>.json` and `recovery/play-<id>.json`.
They are autosaves: Analyse writes its game after every change (an empty board removes the
file), and Play after every move. They are scanned at startup and included in backups, and
store PGN including clock metadata. Startup restores Analyse games silently; an unfinished
engine game opens in Analyse, which keeps it from then on, rather than restarting an engine.
Saving to My games or a PGN file is a separate, explicit copy.
Study recovery lives inside `repertoire.json`, alongside cards and append-only review events,
so queue advancement and scheduling commit together. Evidence records hints, reveals,
failures, active training time, requested/applied grades and before/after cards. Review IDs
reject duplicate submission. Failed or revealed attempts schedule Again; hints cap at Hard.

The visible repertoire remains a tree. Reply lookup, card propagation, unique coverage,
drills, gaps and leak grouping compare full legal-en-passant FEN identity without clocks.
Leak and gap scans build a `RepertoireIndex` (position to prepared moves) once, then play
each game forward a single time and look each ply up, rather than walking the whole tree per ply.
Legacy path cards are retained in `legacy_cards` when merging schedules. Any-reply practice
accepts prepared alternatives; every-reply practice asks for the queued answer explicitly.

Settings exports versioned profile archives containing config, repertoire (including study
history), recovery records, notes and all managed game databases. Export and preview validation
run in background tasks. SQLite snapshots/restoration use its online backup API, including WAL
contents. Restore validates payloads, migrates legacy JSON/TOML defaults, previews files and
offers keep/replace conflict policies. It stages rollback data before applying any files and
rolls back on an apply failure. Applying a restore is currently exclusive on the UI thread;
large restores can pause the window. Restart after restoring engine and shortcut settings.

## Optional engine downloads

`config/engines.json` is the versioned bundled catalog, documented and accompanied
by a JSON schema in `config/`. Settings lists compatible builds and can download,
verify, install and register them. `engine_catalog.rs` uses blocking HTTPS on a
background task, streams bounded downloads, checks pinned SHA-256, extracts only
safe ordinary files, adds any further pinned files such as networks, and atomically publishes a staged version directory. License
and corresponding-source references remain with every installation. Cancellation
and failures preserve existing engines; UCI handshake success is required before
registration. Installed engines need no network connection. Catalog entries carry
options as data and never run shell install commands.

The Stockfish prerelease row is the one entry that is not pinned. `stockfish_dev.rs` asks
the GitHub API for Stockfish's newest `stockfish-dev-*` prerelease on the install task,
copies the bundled Stockfish entry under the id `stockfish-dev`, and points each platform's
build at that release's asset with the SHA-256 digest GitHub reports. Builds without a
digest or with an unexpected URL are dropped, the result goes through `Catalog::parse`'s
checks, and `engine_catalog::install` then handles it like any other entry. Each prerelease
installs into its own version directory.

## Document tabs

`Workspace` owns a typed list of tab entities and tracks the active tab and last
selected tab per mode. Its public screen fields point at the current entity for
each mode, so existing cross-screen actions target that mode's selected document.
Analyse, Play and Database can have multiple independent entities; Train, Puzzles and
Settings remain singletons. Database/game-to-analysis actions create a new tab.
A game opened from the Database tab keeps a `DbGame` link (file and game id), so
Save in Analyse replaces that stored game instead of adding one to My games. The
mainline goes to `moves` and the position index; the full movetext with comments,
variations and NAGs goes to the `annotated` column, which `GameDetails::to_pgn`
prefers. The scoresheet shows a strip naming the database, whether there are
unsaved changes, and the stored review's findings. The review also fills the eval
graph. Loading any other game clears the link.
Analyse keeps the best eval known for each move (from the game's own comments, a
stored review, or the engine, whichever searched deepest, with mate distances
when known). The scoresheet shows it beside each mainline move. Save, Save as,
Copy PGN and Copy PGN from here write it into the move's comment as
`[%eval 0.35,24]` or `[%eval #-3,30]`, replacing an older, shallower `[%eval]`.
The tab's own game is not changed, so analysing alone never marks it unsaved.
The tab strip scrolls horizontally; tab keyboard actions remain available during
text entry without enabling move-navigation keys inside inputs.

Tabs can be renamed (double-click, or the context menu); an empty name restores the
screen's own title. Every change to the open tabs, their order, names or the active tab
writes `config.session`: one entry per tab with its kind, id, name and, for Analyse and
Play, the bare file name of its recovery file. Analyse tabs also save their opening-tree
database, restored only if that database still exists. At startup without `--screen`,
`restore_session` rebuilds that list, reusing the screens made at start for the first
tab of each kind, and shows the saved active tab. Without a session, startup falls back
to scanning the recovery directory. Recovery files of tabs closed before quitting are
left on disk but not reopened, and new tab ids start above every id found there so a
new tab never picks up an old file.

Only the visible `LiveAnalysis` searches through the shared engine registry.
Deactivation only sends `stop` and cancels readers while retaining its position cache;
the processes keep running, so networks and hash survive a tab switch, and idle
registry handles remain available to Settings and log windows. Activation attaches
readers to the running processes (quitting those no longer used for analysis; the
registry replaces a process whose binary changed) and restarts from the selected tab's
position. Search ids come from one global counter, so a late event from the previous
tab's search never matches the new tab's. Inactive views ignore
late engine events and configuration notifications cannot start background analysis.
Settings › Engines › Leaving an Analyse tab chooses what a hidden tab does: keep
analysing (`analyse_in_background`, only while a tab other than Analyse is shown),
pause (`pause_in_background`: `set_paused` before deactivating, so it keeps its lines
and stays paused on return, marked with a pause icon in the tab strip) or stop (the
search restarts when the tab is shown again).
Tabs that are not shown carry an `accent` dot while engines work for them: an Analyse
tab analysing in the background, a Play game whose engine is thinking, a Database review,
a running tournament or test-position run. `Workspace` observes every tab entity and
redraws the strip only when a tab's mark changes.
Closing all tabs preserves analysis snapshots and suspends Play games, then opens a fresh
Analyse tab numbered one. Reopening closed tabs assigns new numbers after a reset.
Recovery file numbers advance independently of visible tab numbers to keep snapshots separate.

Each Play game already owns its own engine and clock. In an engine vs engine game
each side has its own process, options and strength limit (the same engine may be
picked twice), and the board stays read-only. Each best move starts the next side’s
search. Play retains each side’s latest analysis, normalises scores to White and
converts PVs from the searched position to SAN. Each engine match move stores standard
`[%emt]`, optional `[%clk]` (for game clocks), and `[%eval]` with depth in its tree
comment before recovery or PGN export. Only scores from that move’s search are used.
PGN annotation parsing retains signed mate distances alongside graph centipawns;
Analyse restores those distances for move-list labels and subsequent export. Starting a match folds setup away
and places moves and both search lines beside the board. The move list scrolls
independently and follows new moves with a visible scrollbar. Play routes move
navigation shortcuts to a separate review cursor, keeping the board and move
highlight together without changing the live game or engine searches; returning
to the latest move resumes following. Each PV move keeps its resulting position
for a read-only hover board. Match starts save both sides’ typed time values, units and search limits
in `config.play_engine_times`, which seeds future match setups. Match setup overrides each engine’s
Threads and Hash within its advertised UCI bounds. Clockless games use a fixed
node or depth limit per move and run no clock task. A local PGN or EPD book loads
on the background executor; its first game or position seeds the game tree. Open games continue when
switching tabs; closing suspends them and reopening resets the clock tick origin
and resumes the search. Dropping a game quits its process. The last ten closed
entities can be reopened; autosave files keep every document independently.

## Global search

The shell's Ctrl K field shows up to eight local game matches while typing.
After a 200 ms debounce, it searches player names, events and ECO codes in the
registered databases through `db::Database::search_games`. Queries and loading
selected games run in `cx.background_spawn`; replacing the pending UI task
prevents an older query from replacing current suggestions. Arrow keys select a
suggestion and Enter opens it in Analyse. Without a selected suggestion, Enter
keeps the FEN-opening and database player-filter behavior.

## Documentation website

`website/` is a standalone static Vite site with no dependency on the Rust build or app
runtime. It imports the six demo screenshots from `docs/screenshots/` (Forest) and
`docs/screenshots/<palette>/` (the other palettes), which `scripts/website_screenshots.sh`
captures. Vite builds two HTML entry points: the screenshot gallery (`index.html`) and
documentation (`docs.html`). Both pages offer the app's seven palettes: `src/style.css`
holds them as CSS variables under `data-theme`, an inline script in each page head applies
the saved choice before the first paint, and `src/theme.js` fills the top-bar menu and
swaps the gallery's screenshots to match.

Guides are Markdown files under `website/content/`, organized by category.
`content/navigation.json` defines category names and page order. The Vite plugin in
`build/docs.js` uses Marked to render guides and inject their articles and sidebar into
the docs HTML template during development and production builds. It validates titles,
unique topic slugs and relative guide links, resolving those links to URL hashes.
Guide titles and section headings have permalink anchors. Section IDs include the topic
slug and disambiguate repeated headings; the browser reveals the containing guide before
scrolling to a linked section.
Content edits reload the development preview; Markdown parsing stays out of the browser.

The docs use categorized sidebar links and hash-based topic navigation. Top-right search
filters the rendered topics locally by all entered words; Ctrl/Cmd+K focuses it and Escape
clears it. There is no backend, account state or database access. Vite emits relative asset
paths so the build works under the GitHub Pages `/fast/` project path or a custom domain.
`.github/workflows/pages.yml` tests and builds the site on relevant pull requests and deploys
`website/dist` to GitHub Pages on pushes to `master` or manual runs.

## Chess960 and exact position patterns

`chess_core::Variant` belongs to each `GameTree`; its positions use the matching Shakmaty
castling mode. FEN import detects X-FEN and Shredder-FEN castling rights. PGN import also
honours the Variant tag, including when castling rights have disappeared. Chess960 PGNs
always carry Variant, SetUp and FEN. Standard numbering and its inverse live in
`chess_core::chess960`; the last chosen number is saved in config.
File › New Chess960 game (Ctrl/Cmd Shift N) opens a new Analyse tab on a random start
position, and the position editor's Chess960 switch gives any set-up position Chess960
castling, taking each side's outermost rooks beside the king.

Analyse, Play, Test positions and database review set `SearchRequest::chess960`. The engine
supervisor checks the advertised option, sets UCI_Chess960 before searching, synchronises
with isready, and resets the option before a subsequent standard game. Move histories and
root restrictions use the game's castling notation; returned moves are resolved against
its positions. The board favours an ordinary king step when a castling destination is
ambiguous; dropping the king on its rook always selects castling. Board animations move both
king and rook to their final squares, including when either piece stays put. The position
editor retains the variant and original rook squares. Databases migrate a
`games.chess960` flag so export and review preserve the variant even without castling rights.

`chess_core::PositionPattern` contains a pawn-only Zobrist hash and a 60-bit signature of
piece counts by colour (six bits for each non-king role). These ignore turn, castling and
move counters. The optional `structure_positions` table stores game id, ply and both
signatures; consecutive unchanged patterns share their first ply. Two secondary indexes
cover pawn and material searches. Both enabled criteria must match the same indexed row.
Normal databases leave this table empty. This keeps the existing positions table and
ordinary import costs unchanged apart from the empty schema.

File import can enable the index, and indexed databases maintain it during later imports,
including account updates. Replacing or deleting games updates the index in the same
transaction. Building it for an existing database runs on `background_spawn`, reports
progress through a channel, and checks cancellation for every position. One transaction
publishes a complete index or rolls back; readers retain the previous complete index under
WAL. Closing the tab cancels the build. Exact-search fields persist in saved searches;
matching games preview and open at the first matching ply. Approximate structure matching
and model-game ranking remain roadmap work.

The Analyse board column fills its available height. The game graph below the board
and navigation grows into the remaining space, retaining a minimum height when
the column needs to scroll. Eval, time, depth and bar views share this layout;
tournament graphs keep their explicit heights.


## Puzzles

`puzzles.sqlite` (`db::PuzzleStore`) holds every puzzle, the attempts, repetition cards for
puzzles from games, the puzzle sets made from databases, and the user's Glicko-2 rating in `meta`. Puzzles follow the
Lichess format: `moves[0]` is the opponent's setup move and the user plays every other move.
`trainer::Solver` checks each move and accepts any checkmate, as Lichess does.

- **Lichess puzzles** come from `lichess_db_puzzle.csv.zst` (downloaded with
  `database_sources::download`) or a local `.csv` / `.csv.zst`. The import replaces the old
  Lichess rows in one transaction, so Cancel keeps them. It drops the `(source, shuffle)`
  index while inserting and builds it again at the end. `shuffle` is a hash of the id. Picking
  walks that index from a random point and stops after a batch that passes the rating, theme
  and opening filters. That takes under a millisecond at 5 million puzzles; sorting a rating
  band took over a second. Themes are stored with spaces around them and matched with
  `instr`. Importing 5 million puzzles takes about a minute and about 1 GB.
- **Puzzles from games** come in sets, one per database, saved in the `game_sets` table with
  whose moves count (the user's names from Settings, both players, or one typed name, matched
  as part of the stored name). `puzzle_sources::make_game_set` reads the latest review of each
  game and takes the chosen players' `?` and `??` moves from `review::review_findings`. Each
  puzzle starts before the opponent's previous move and asks for the first move of the
  engine's line. `PuzzleStore::replace_game_set` then makes the set hold exactly those
  puzzles: the id `g:<file>:<game>:<ply>` finds the old ones, a changed position or answer
  is updated in place and keeps its attempts and card, and puzzles no longer found are
  removed with their cards. `AppModel::make_puzzle_set` runs one set at a time on a background
  thread and queues the rest. A batch review updates its database's set when it ends, and
  My games gets a set of the user's moves even before one is made by hand.
- **Which mistakes:** besides the `?` or `??` mark, a move must lower the mover's expected
  score by at least 0.2 on Lichess' logistic curve (`1 / (1 + e^(-0.00368208 * cp))`). Mates
  are stored as a very large score, so a lost position that gets mated sooner, or a won one
  that wins by less, gives no puzzle.
- **One clear answer:** `puzzle_check::OnlyMoveCheck` then searches each candidate's
  position (after the setup move) with MultiPV 2 for 400,000 nodes, using the batch
  review's engine, threads and hash, or else the first analysis engine.
  `puzzle_check::solve_all` runs as many engines side by side as the batch review's
  "engines at once" and saves each verdict as it arrives. The best move's
  expected score must beat the second's by 0.3, so positions with several wins, several
  mates or several fine moves are dropped, and the move it finds becomes the answer. While
  the next position after the opponent's best reply (taken from the engine's line, so each
  step costs one search) also has one clearly best move, the
  solution goes on, up to three of the solver's moves, so a fork is played to the piece it
  wins. Later moves need a gap of 0.15, and while the solver is still down material
  against the start, the engine's best capture continues the line even when another move
  also wins. Verdicts
  are kept in the `only_moves` table by position, setup move and engine, so an update
  searches only new positions. The engine starts only when one is needed, and the library
  row shows how many positions are checked.
- **After a puzzle** the board takes moves for either side and a `kibitz::Kibitz` process
  (the first analysis engine, with the kibitz threads and hash) searches whatever is on it,
  with the best move as a `q_best` arrow. It stops when the next puzzle is dealt or the tab
  is hidden. For a puzzle from a game, the Game panel reads the game in the background and
  lists its moves up to the setup move, but only when replaying them reaches the puzzle's
  position, since the game may have been edited or re-imported.
- **Moves panel:** the game's moves before the puzzle and every move played on the board are
  one list of positions. Clicking a move or Prev / Next / First / Last move (← → by
  default) shows that position read-only; the board takes moves again at the latest one.
  After the puzzle the engine analyses whichever position is shown.
- **Rating:** only Lichess puzzles are rated, and only on the first try. A wrong move, a hint
  or Show solution counts as a loss. Puzzles from the user's games use the Train scheduler's
  `Card` instead: a miss is due again the next day and appears under Missed.
- Every store access, including picking the next batch, runs on a background thread with its
  own connection. The screen keeps about 20 puzzles queued.

## Train recall phases

Train hides the repertoire tree during recall and displays only the path to the
question, because tree row labels can include future moves. After a correct answer
or reveal, the tree and learning notes become available. The recall controls
(Hint, Show answer, Skip) and the trainer's message sit in a Drill panel at the
top of the right column, above Leaks, so the board takes the full height of its
column. Once answered, the recall controls are replaced by grading controls: mistakes and reveals allow only Repeat, while hints
cap the available grades at Hard, matching the scheduler's evidence rules.
Progress counts finished queue entries, excluding the unanswered question and
entries awaiting repetition. An exhausted queue distinguishes a completed session
from an empty repertoire or a day with no scheduled positions; the persisted
session counters preserve this distinction after restarting.
Drill these lines practises the leaks the Leaks panel lists (the first two seen in
at least two games) that have a prepared move. They go to the front of the current
session; queued drills for the same position and answer are dropped so nothing is
asked twice, and the rest of the session stays behind them.

Play and Tournament share `controls::ClockInput` and `TimeInput`: separate base time and
increment fields with unit selectors. Decimal values and explicit unit suffixes are parsed
as integer milliseconds; Play passes those directly to its clocks and UCI requests, while
Tournament formats exact decimal seconds for fastchess.

Engine matches in Play keep clock increments and optional per-move depth or node limits
separately for White and Black. The clock task skips a side with an unlimited clock,
and each search uses the moving side’s limit or both sides’ remaining clocks and increments.

Shared dialogs use `ui::widgets::modal` for initial focus, Escape dismissal and
backdrop clicks. Each caller supplies its close callback; dialog dismissal does not
depend on the workspace knowing which screen owns it.

Engine matches in Play retain per-move node counts in `[%nodes]` PGN comments alongside
evaluation, depth and elapsed time. The Eval, Nodes, Depth and Time graph tabs read those annotations
from the current game path, with one series per engine and scrubbing linked to the board.

Play writes event, site, UTC start date and participant headers when creating a game,
then refreshes engine participants from each process’s UCI identification. Recovery
and Analyse use the same game headers.
