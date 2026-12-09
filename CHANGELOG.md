# Changelog

Settings › Changelog shows this file. Describe the finished changes since each release, combining related work into one short line.

## Dev

- Puzzles: with no puzzles to deal, the screen no longer stays on Finding a puzzle… and shows what to do next, without an empty Nothing to solve box.
- Puzzles: with no puzzle to show, the board column says what to do next from what you already have: download the Lichess puzzles, switch source, make or update a puzzle set, or loosen the filters.
- Settings: new Violet, Ice, Terracotta and Electric violet boards and a lighter Graphite, each with its own last-move, selected-square, move-dot and outline colours; Violet is the board for the Pure black palette, whose accent is now a softer violet.
- Board: on the Graphite board the selected square and legal-move dots use a brighter green, so they stand out on the dark squares.
- Puzzles: the puzzle rating shows only with Lichess puzzles, since puzzles from your games are not rated.
- Puzzles: the side column holds the rating, analysis, moves and, level with the bottom of the board, a fixed box with Hint, Show solution and, once solved, a large Next, so nothing moves when a puzzle ends; themes show beside the heading.
- Puzzles: a combination that sacrifices material goes on until it wins the material back, such as Rxf7 Rxf7 Qxc8+, and Next sits to the right of the board, halfway down.
- Puzzles: checking positions while a set is made is several times faster: it runs as many engines at once as a batch review and searches less per position.
- Puzzles: a puzzle from your games goes on for up to three of your moves while each one is the only good move, so a combination such as a fork is played out to the piece it wins.
- Puzzles: the Moves panel lists the moves before and during the puzzle; click one or use the arrow keys to see earlier positions.
- Puzzles: Next sits centred under the board, and clicking a move in the engine's line after a puzzle opens the line in Analyse up to that move.
- Puzzles: a mistake in your games becomes a puzzle only when the position had one clearly best move, which an engine checks while the set is made, with its progress in the library; positions are checked once and the result kept for later updates, and a notification says so when no suitable positions are found.
- Puzzles: once a puzzle is over, the first analysis engine analyses the board and you can play moves for either side; puzzles from games show the moves that led to them, and Next is a large button beside the board.
- Puzzles: a move in your games becomes a puzzle only when it gives away at least a fifth of the expected score, so being mated sooner in a lost position or winning less in a won one no longer counts.
- Puzzles: Make puzzles turns the `?` and `??` moves in any database's reviewed games into a puzzle set, from your moves, both players' or one player's; Update makes the set again for new games or another engine's review, keeping your progress, and Games and Missed can deal from one database.
- Puzzles: a new tab with the Lichess puzzle database (downloaded or imported from a file), filters for rating, theme and opening, and a puzzle rating.
- Puzzles: your `?` and `??` moves in reviewed games of My games become puzzles, and missed ones come back the next day.

## 0.2.2

- Analyse: the Online panel no longer shows a tablebase entry for positions with too many pieces.
- Play: queue several premoves, as on Chess.com; the board shows where they leave the pieces, and an illegal one drops the rest.
- Analyse: Engine › Engine plays White or Black lets the engine answer for that side on the Analyse board, searching the nodes per move set in Settings › Analysis; its lines, arrows and evaluations stay hidden while it plays, and you can queue several premoves during its turn.
- Analyse: when backwards analysis finishes, each inaccuracy, mistake and blunder gets its symbol, a comment such as "Mistake. dxc5 was best." and the engine's best line as a variation, as on Lichess.
- Analyse: going back through an analysed game keeps each move's inaccuracy, mistake and blunder marks, which change only when a deeper search finds otherwise.
- Analyse: cached analysis keeps its depth, nodes, speed and time, with the new search's depth beside them, and Replace cached analysis switches to the running search without restarting it.
- Analyse: evaluations of 20 pawns or more show their score instead of a bare # or -#, and are saved with the game.
- Analyse: the log holds still while reading back through it, instead of jumping as new engine lines arrive once it is full.
- Analyse: the scroll wheel over the board steps through the moves, down to go forward and up to go back.
- Analyse: a pencil button after the note tags opens a dialog to add, rename and delete tags, with a link on to Settings.

## 0.2.1

- Menus: the Go, Edit and Engine menus are fully translated.
- Settings: the OLED theme is now called Pure black.

## 0.2.0

- Settings: the interface is available in Simplified Chinese.
- Settings: a new OLED theme with a pure black background.
- Database: a Databases view compares all databases by games, players, events, size and index state, with every action on the selected one as a button; removing a database asks first.
- Database: every action has one place: Add games beside the picker, the Databases view for the database itself, and buttons above the table to review, export, copy or move and delete the matching games.
- Database: imports, downloads, copies, index builds and reviews show together in one strip above the table, each with a progress bar and its own Cancel, and work on different databases can run at the same time.
- Database: importing PGN files is many times faster and lists the games about twice as soon, indexing their positions afterwards in a smaller index; existing databases are updated once in the background.
- Database: copy or move games into another database or a new one, and merge a whole database into another.
- Database: batch review runs engines with its own threads and hash, set in its dialog; its progress moves within each game, and an engine crash keeps its error with a button that opens the engine's log.
- Database: the Position filter takes the Analyse board with Use board and finds games reaching it or sharing its pawns or material; saved searches keep it.
- Database: drag games in the table into your own order while it is sorted by #.
- Database: the preview and Analyse show your side at the bottom when you played Black, matched by your player name and accounts; turn it off in Settings › Board.
- Database: the preview opens at the position the search matched, and on narrow windows a Preview button shows it in place of the filters.
- Database: the score and most common leak show only when a player is set.
- Database: exporting games never leaves half a file behind.
- Analyse: the moves pane marks inaccuracies, mistakes and blunders from the game review with ?!, ? and ?? in their quality colour.
- Analyse: the Table and Text layouts of the moves pane are one switch.
- Analyse: the Explorer counts a position that repeats within a game once.

## 0.1.6

- Analyse: Engines, Explorer and Position note are tidier rounded cards with larger buttons and the best engine line marked.
- Analyse: annotated moves are coloured as a whole, with matching move-quality colours in every theme.
- Analyse: engine rows show tablebase hits.
- Analyse: the Threads stepper works again.
- Analyse: click the saved board image path to open its folder.
- Train: finding leaks and book gaps is much faster on large collections.

## 0.1.5

- Analyse: drag any panel, including the moves and the game review, left of the board, under it or beside it. The board can be made wider, and narrow windows stack the panels under it.
- Analyse: one compact Engines panel shows each engine's lines, WDL, nodes and hash, with cloud and tablebase results. Click a move in a line to preview it, and add engines from the panel.
- Analyse: a new Explorer panel shows moves from a database, your own games or your repertoire, with results and average rating.
- Analyse: the game review shows each side's accuracy and errors over a shaded eval graph. Backwards analysis uses one engine chosen in Settings › Analysis.
- Analyse: a game card above the moves shows the players, event and opening. The moves gain Notes and Headers tabs, coloured symbols and marked book moves.
- Analyse: auto-play and a move scrubber under the board, an arrow legend, and a status bar with the FEN and main shortcuts.
- Analyse: position notes have quick tags, which you can edit in Settings › Analysis.
- Analyse: panels no longer jump while engine lines or Explorer moves load.
- Database: Add database › Web offers free collections such as The Week in Chess, Lichess Elite and TCEC, and shows the download size first.
- Database: imports also read PGN.zst and 7z archives.
- Top bar: the engine button shows how many engines are running and opens a menu to manage them. A + button opens a new tab.
- German: labels that still showed in English are translated.
- Demo: new Analyse tabs start on an empty board.

## 0.1.4

- Board: larger pieces pick up immediately on press, stay where dropped and deselect when clicked again.
- Board: draw arrows and circles in green, red, blue or yellow with Lichess-style modifier keys.
- Analyse: choose Time, Depth, Nodes or Infinite search limits with an editable value.
- Analyse: Cloud scores use White's perspective, matching engine evaluations.
- Analyse: show ! and !? badges on the board; live analysis waits for depth 10 before showing mistake badges, which can be limited to game reviews in Settings › Board.
- Analyse: Line preview draws hover arrows only for the next playable move.
- Play: follow engine matches with per-move depth, nodes, hash use and thinking time, and open either engine's UCI log.
- Play: engine match actions stay visible, New game stops the running match and game setup shows the chosen start position.
- Chess960: Random chooses from all 960 positions, and random colour works correctly on Windows.
- Performance: large PGN imports, database recounts, tournament game loading and backup restores keep the window responsive.
- Interface: clearer table headings, consistent panel headers and missing values, keyboard sorting in tournaments and readable analysis colours in light themes.
- Settings: board and piece set names fit under their previews; sound sets are simplified, with removed sets falling back to Classic.

## 0.1.3

- Play: match two engines with separate strength, threads, hash, clocks and search limits, plus a PGN or EPD opening book.
- Play: follow engine matches with live evaluations, PV previews and graphs for evaluation, nodes, depth and thinking time.
- Play: browse earlier moves with the scrollbar or arrow keys while engines continue playing.
- Play: saved match PGNs include engine names, event, date, move times, remaining clocks and evaluations with depth.
- Play: choose Full strength to play an engine without a rating limit.
- Play and Tournament: set time and increment separately, with selectable units and fractional durations.
- Files: browse for opening books, tournament engines, working folders and Syzygy folders.
- Analyse: use a kibitz engine to explore previewed lines while the main engine analyses the game.
- Analyse: analysis runs for 30 seconds by default, with Infinite available for longer searches.
- Analyse: choose whether background tabs keep analysing, pause or stop, with tab indicators showing their status.
- Analyse: engines stay loaded across tab switches, preserving their networks and hash.
- Analyse: see evaluations in the scoresheet, including imported mate distances, and preserve evaluations and timing when editing PGN comments.
- Analyse: see database move frequencies, game counts and results, and use My moves to show or hide personal move columns.
- Analyse: start Chess960 from the File menu or the position editor.
- Analyse: read engine statistics from more UCI output formats and browse the log without losing your place.
- Analyse: the game graph fills the available space, with square side panels and readable previews in light themes.
- Database: select collections from a searchable toolbar and add local or web collections.
- Database: manage collection descriptions, reference selection, statistics, player aliases, cleanup and removal.
- Database: fold search filters, see the active filter count and find review and export under More actions.
- Database: choose the folder and filename for PGN exports, with a Windows file picker fallback under WSL.
- Train: use a Drill panel beside the board, import from the Repertoire panel and practise listed leaks within the current session.
- Train: the repertoire stays hidden until you answer, with repeated positions after mistakes or reveals and clear grading and session feedback.
- Settings: find each setting on one page, with backup under Data and large engine hash sizes shown in GB.
- Settings: engine checks allow more startup time, explain failures and let you retry with installed files.
- Tabs: close all tabs from the context menu to start a fresh Analyse tab with numbering reset.
- Dialogs: Escape closes dialogs while editing text fields.
- Themes: disabled primary buttons are readable in Paper and Sand, and tournament colours follow the active palette.
- macOS: the title bar is merged into the top bar.

## 0.1.1–0.1.2

- Database: create, rename and duplicate databases, and edit or delete games.
- Database: preserve PGN comments, variations and NAGs, and re-import games from their source file.
- Database: download and update Lichess and Chess.com games, skipping games already stored, with progress and cancellation.
- Database: filter by date, event, result, rating and length, save searches and get player-name suggestions.
- Database: search exact pawn structures and material with an optional, cancellable index.
- Database: sort games by file order or any column, with a highlighted database selection and readable game counts.
- Analyse and Play: start Chess960 by position number or Random, with PGN and FEN support.
- Analyse: use Chess960 castling controls and see warnings for unsupported engines.
- Analyse: choose any database for opening-tree counts, open matching games and save comments back to the source database.
- Analyse: fold the scoresheet and use a fixed-height Line preview with controls that stay in place.
- Play: run engine self-play, start from a pasted FEN and open finished games in Analyse.
- Train: hear board sounds and see clearer feedback for wrong answers.
- Tournament: use Chess960, engine arguments, colour-order options, the SPRT Elo model and tablebase adjudication.
- Tournament: view games file notation and per-move search details, including nodes, depth, speed and PV.
- Tabs: cycle with Alt+arrows as well as Ctrl+Tab.
- Settings: browse the changelog and keep using the app while account downloads start.
