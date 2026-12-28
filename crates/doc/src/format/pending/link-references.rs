//! A component linked to a design that has no bodies saves `references` on its design link: the
//! sketches and construction geometry the link brought into the component, as the feature's id in
//! the linked design and its id here, so Update Links moves the same copies to where the design has
//! them now (#16826). The link's Import feature then holds records with no body. Older designs need
//! no transformation: such a design could not be linked before, and a link without the field brings
//! its bodies and images only, as it always did. The last release warns about the newer format
//! number and opens the design with the copies where they were saved; it cannot read `references`,
//! which it keeps when it saves the design.
