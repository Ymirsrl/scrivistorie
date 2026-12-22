# L'ambiente in cui si compila l'AppImage di Scrivistorie (vedi build.sh e docs/app.md).
#
# Ubuntu 22.04 perché l'AppImage parte solo dove la glibc è uguale o più nuova di quella con
# cui è compilata: la 2.35 copre Ubuntu 22.04 e successive, Debian 12, Fedora 36 e
# successive, le Arch e derivate aggiornate.
FROM ubuntu:22.04

ARG DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl wget file pkg-config patchelf git \
        libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev \
        libxdo-dev libssl-dev libdbus-1-dev xdg-utils \
    && rm -rf /var/lib/apt/lists/*

# Rust in una cartella di sistema, leggibile da chiunque: il container gira con l'utente di
# chi lancia build.sh (i file in target/ restano suoi), con il registro di Cargo in un volume.
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable \
    && cargo install tauri-cli --version "^2" --locked \
    && rm -rf /usr/local/cargo/registry /usr/local/cargo/git \
    && chmod -R a+rX /usr/local/rustup /usr/local/cargo

# I punti dei volumi (registro di Cargo, HOME): un volume nuovo prende i permessi da qui,
# così l'utente non root del container ci scrive.
RUN mkdir -m 1777 /cargo /casa

# linuxdeploy (scaricato da tauri-cli) è a sua volta un'AppImage: nel container non c'è FUSE.
ENV APPIMAGE_EXTRACT_AND_RUN=1
