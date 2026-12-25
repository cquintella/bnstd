// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The open modes of `Open`, `OpenExisting` and `OpenReadOnly`.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenMode {
    CreateOrReadWrite,
    ReadOnly,
    ExistingReadWrite,
}
