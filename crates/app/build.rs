// SPDX-License-Identifier: GPL-2.0-only
//! Intègre le logo à l'exécutable Windows (Explorateur, raccourcis, barre des tâches).

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/logo.ico");
    #[cfg(windows)]
    winresource::WindowsResource::new()
        .set_icon("assets/logo.ico")
        // nom affiché par Windows, sinon la description du paquet
        .set("FileDescription", "tg-rust")
        .set("ProductName", "tg-rust")
        .compile()
        .expect("intégration de assets/logo.ico à l'exécutable");
}
