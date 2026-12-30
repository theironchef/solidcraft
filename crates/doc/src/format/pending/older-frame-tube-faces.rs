//! A Frame Member without `section_face_order` (one an older build made, #23812) saves
//! `tube_faces`: for each tube, by its line, the numbers its faces have (`face:<k>`), the side of
//! each segment of the section first, then the start and the end cap. The kernel numbers a tube's
//! faces another way round at some lengths, so with this a reference to `face:17` stays on its side
//! when the frame is resized. A Trim/Extend of such tubes saves its own, by Frame Member and line.
//! A design saved before it has none: it gets the numbers its tubes have as it opens, so every name
//! it holds keeps its meaning. No step rewrites it. The last release warns about the newer format
//! number, doesn't read the field, and numbers the faces as the kernel does.
