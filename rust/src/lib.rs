use godot::prelude::*;

mod audio;
mod bullet;
mod data_node;
mod dev;
mod door;
mod drone;
mod fx;
mod gun;
mod helpers;
mod kit;
mod player;
mod traverse;
mod viewmodel;

struct WssFps;

#[gdextension]
unsafe impl ExtensionLibrary for WssFps {}
