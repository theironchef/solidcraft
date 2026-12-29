//! Save how far a note's text was moved from its usual place by the point it is pinned to
//! (`text_offset`: right and down, in screen points; left out while it has not been moved). Older
//! designs' notes have none and are drawn as before; nothing is rewritten. The last release warns
//! about the newer format number and opens the design; it draws such a note's text by its point,
//! and keeps the distance it can't read when it saves.
