use godot::prelude::*;

mod audio;
mod bullet;
mod data_node;
mod fx;
mod gun;
mod helpers;
mod kit;
mod player;
mod viewmodel;

struct WssFps;

#[gdextension]
unsafe impl ExtensionLibrary for WssFps {}
