//! A check of the inspection plan saves what it holds the part to (`nominal`): the size read off
//! the model's exact face when the check was added (a diameter, a distance), where that face was
//! (a point and a direction: a round face's axis, a flat face's plane, the normal at a point), a
//! distance's second face and a round face's extent along its axis. A scan is then measured
//! against that, not against whatever the model reads after a later edit. It is optional: a check
//! of an older design has none and reads the model each time, as before, until its nominal is
//! taken (`inspect.check_update`). The last release opens a design with it with a warning about
//! the newer format and keeps what it can't read.
