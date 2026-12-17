# dronerefly-player

The player of a flight as a widget that an app embeds: views of one flight, the map, the charts, the instruments and the lists, all on the same clock, drawn with egui.

It opens no window, keeps no key, has no layout and saves nothing. It reads no log either: its host gives it a flight, or a flight file (`.refly`), and makes the exports. Its host gives it a session and options (`Player::new`), says each frame which views there are (`set_views`), draws each where it wants it (`show`), then ends the frame (`end_views`), which tells the views whose options the user changed. The options of a view are data, for the host to keep. The app, `apps/app`, is its first host: the layouts, the docking and the messages are its own.

A host must use the same egui version as this crate, with wgpu as egui's renderer: the map draws with it (`install_map_renderer`).
