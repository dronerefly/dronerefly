# Icons

The icons the user can give a tab, from [Lucide](https://lucide.dev) 1.94.0, under the ISC License; the licence is next to them. Their curves are turned into lines, so that they are drawn like the app's own icons.

To add one, name it in `KEPT` in `xtask/src/icons.rs`, then unpack the `lucide-static` package from npm and run:

```sh
cargo xtask icons <folder of the package>
```

A tab keeps the name of its icon: one that leaves the list shows the tab's default icon instead.
