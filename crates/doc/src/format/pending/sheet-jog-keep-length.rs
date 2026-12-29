//! A sheet metal jog may save `keep_length: true`: the side that moves then stays where it was along
//! the panel, and the flat pattern grows by what the step uses up (#27478). A jog from before it has
//! none and keeps the flat's size as it did; no step is needed. The last release opens a design with
//! it with a warning about the newer format, makes the jog out of the sheet as it always did, so that
//! side comes nearer to the line, and keeps the mark.
