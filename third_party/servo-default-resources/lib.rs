/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

use std::path::PathBuf;

use embedder_traits::resources::{Resource, ResourceBytes, ResourceReaderMethods};

/// A default resource reader that provides baked in resources.
pub struct DefaultResourceReader;

impl ResourceReaderMethods for DefaultResourceReader {
    fn sandbox_access_files(&self) -> Vec<PathBuf> {
        vec![]
    }
    fn sandbox_access_files_dirs(&self) -> Vec<PathBuf> {
        vec![]
    }
    fn read(&self, file: Resource) -> ResourceBytes {
        ResourceBytes::from_static(match file {
            Resource::BluetoothBlocklist => &include_bytes!("resources/gatt_blocklist.txt")[..],
            Resource::DomainList => &include_bytes!("resources/public_domains.txt")[..],
            Resource::HstsPreloadList => &include_bytes!("resources/hsts_preload.fstmap")[..],
            Resource::BadCertHTML => &include_bytes!("resources/badcert.html")[..],
            Resource::NetErrorHTML => &include_bytes!("resources/neterror.html")[..],
            Resource::BrokenImageIcon => &include_bytes!("resources/rippy.png")[..],
            Resource::CrashHTML => &include_bytes!("resources/crash.html")[..],
            Resource::DirectoryListingHTML => {
                &include_bytes!("resources/directory-listing.html")[..]
            },
            Resource::AboutMemoryHTML => &include_bytes!("resources/about-memory.html")[..],
            Resource::DebuggerJS => &include_bytes!("resources/debugger.js")[..],
            Resource::JsonViewerHTML => &include_bytes!("resources/json-viewer.html")[..],
        })
    }
}

// Mercury: not registered here. Servo allows one resource reader per process and picks one at
// random when there are two (`servo-embedder-traits` `resources.rs`); Mercury registers its own
// (`talaria-servo` `resources.rs`), which serves these files for every resource it does not
// replace. Upstream registered `DefaultResourceReader` with `submit_resource_reader!` here.
