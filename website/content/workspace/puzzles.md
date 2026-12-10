# Puzzles

Puzzles has tactics to solve from two places: the Lichess puzzle database, and the mistakes
in your own reviewed games. Lichess puzzles are rated, and solving them gives you a puzzle
rating.

The tab has three columns. On the left are the puzzle source, the filters and the
**Library**. The board is in the middle. On the right are **Puzzle rating**, **Moves** and the
box with the solving buttons.

## Get puzzles

The **Library** at the bottom left holds every puzzle you have.

- **Lichess puzzles:** **Download** gets the Lichess puzzle database, about 5 million rated
  puzzles (250 MB). If you already have `lichess_db_puzzle.csv` or `.csv.zst`, choose
  **Import file** instead. **Update** downloads it again, and **Remove** frees the space. Your
  attempts and rating stay when you remove the puzzles.
- **From databases:** **Make puzzles** turns mistakes in a database's games into a puzzle
  set. See [Puzzles from your games](#puzzles-from-your-games).

## Choose puzzles

Under **Puzzles**, pick the source:

| Source      | What it deals                                                       |
| ----------- | ------------------------------------------------------------------- |
| **Lichess** | Rated puzzles from the Lichess database                             |
| **Games**   | Puzzles from your games that you have not tried yet                 |
| **Missed**  | Puzzles from your games that are due again, with how many are due  |

For Lichess puzzles you can narrow the choice:

- **Rating range:** the lowest and highest puzzle rating, set with the `−` and `+` buttons.
- **Opening:** type part of an opening name, such as `Sicilian`.
- **Themes:** **Show** lists the Lichess themes, such as Fork, Pin or Mate in 2. Choose one
  or more, or leave **Any theme**.

For **Games** and **Missed**, **Database** picks which puzzle set to use, or **All**.

If no puzzle is left, the board area says why and what to do next: download the Lichess
puzzles, choose another source, make or update a puzzle set, or loosen the filters.

## Solve a puzzle

1. The opponent's move is played first, and is highlighted.
2. Find the best move for your side, shown above the board, and play it.
3. If it is right and the puzzle goes on, the opponent answers. Find the next move.
4. If it is wrong, Fast names your move and you try again. The puzzle then counts as missed.

The box under **Moves** has these buttons:

| Button            | What it does                                          |
| ----------------- | ----------------------------------------------------- |
| **Hint**          | Names the piece to move, such as "Move a knight."     |
| **Show solution** | Plays the solution. The puzzle counts as missed.      |
| **Next**          | Deals the next puzzle. One left half-way is missed.   |
| **Retry**         | Plays the same puzzle again, without changing your rating |

**Moves** shows the moves that led to the puzzle. Click one, or use `←` and `→`, to look at
earlier positions. For a puzzle from your games it also names the players.

## After the puzzle

Once the puzzle is over, an engine analyses the position in the **Analysis** box. You can
play on for either side to try other moves, and **Reset** goes back to where the puzzle
ended. Click a move in the engine's line to open it in Analyse. **Open in Analyse** opens the
whole puzzle there.

The analysis needs an engine. Add one in [Settings › Engines](../getting-started/engines.md).

## Puzzle rating

Each Lichess puzzle you finish changes your puzzle rating, as on Lichess. It uses Glicko-2 and
starts at 1500. A `?` after the rating means it is still provisional, and the `±` figure is how
far it may be off. Your rating moves more while it is provisional.

The table under the rating lists your latest attempts: the puzzle's rating, whether you solved
or missed it, the time you took and your rating after it.

Puzzles from your games and retries do not change your rating.

## Puzzles from your games

Fast can turn your mistakes into puzzles. A puzzle comes from a move marked `?` or `??` in a
reviewed game, when the move gave away real winning chances and the position had one clearly
best move. The puzzle goes on for as long as each move is the only good one, so a fork or a
sacrifice is played out until the material is won.

1. Review your games first with **Review…** in the [Database](database.md) tab, so the
   mistakes are marked.
2. Choose **Make puzzles** in the Library.
3. Choose the **Database**, and **Whose moves**: **Mine**, **Both players**, or **One player**
   with a name or part of one. **Mine** needs your player name under
   **Settings › Databases**.
4. Choose **Make puzzles**. Engines check each position, and the Library shows the progress.

Each set is listed under **From databases** with its number of puzzles. **Update** makes the
set again from the latest reviews, for new games or another engine, and keeps your progress.
Positions already checked are remembered, so an update is faster. The bin button removes the
set; your attempts stay.

### Repeat missed puzzles

Puzzles from your games come back like the moves in [Train](train.md). A puzzle you missed is
due the next day, and one you solved comes back after a growing gap. Choose **Missed** to
solve the ones that are due.
