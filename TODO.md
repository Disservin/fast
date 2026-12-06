# TODO

## Training

- [ ] **Puzzles from a local database**: import the Lichess puzzle CSV,
      filter by rating and theme, and track a rating. Fast has no puzzles yet, and this is
      one of the most-requested items.
- [ ] **Puzzles made from your own games**: find your blunders in
      reviewed games and save the position before each one as a puzzle. Game review and
      account downloads already provide most of the pieces.

## Analyse

- [ ] **Variation navigation**: when the next move has alternatives,
      show a small picker to choose the line, as ChessBase does.
- [ ] **Mixed-colour arrows when engines agree**: suits Fast's multi-engine
      analysis.
- [ ] **Quality labels on every move**: add Best and Excellent alongside
      ?!, ? and ??.
- [ ] **ECO code next to the opening name, with a copy button**.
- [ ] **Clock times in the moves list, and editing them**: `%clk` is already read.

## Database

- [ ] **Opening report**: W / D / L for each move by rating band and by year
      from the reference database. Extends the Explorer.
- [ ] **Player report**: a player's openings by ECO and colour,
      their results and best games. Builds on player aliases and leak finding.
- [ ] **Similar-structure search**: make the exact pawn-structure search
      mirror-tolerant or approximate.
- [ ] **Filters for time-control category and move count**: check what the
      current time-control filter already covers.
- [ ] **Merge duplicate games**, including games contained in longer ones.

## Play

- [ ] **Queued premoves**: Fast supports a single premove today.

## Packaging and quality of life

- [ ] **Flatpak and a portable Windows zip**: alongside the AppImage,
      .deb, .dmg and Windows installer.
- [ ] **Remember and auto-start the last engines in Analyse**:
      check current behaviour first; engines already stay loaded across tabs.
- [ ] **Maia preset for human-like review and play**: Lc0 Maia profiles exist; add a
      one-click "human move probability" view in review.
