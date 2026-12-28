# dronerefly-server

Shares libraries of flights between several people, on a server of one's own. In the making. The desktop app and the web app open its libraries with “Connect to a server…”, in the menu under the name of the library. From app.dronerefly.com, the server must be reached by HTTPS.

```sh
cargo run -p dronerefly-server -- --data data
```

The first time, it writes a code. Open `http://127.0.0.1:8080/setup` with it to make the account that manages the server and the first library, then invite others from the page of the library: each invitation is a link to pass on.

| Role | |
|---|---|
| Reader | Sees all the flights |
| Contributor | Adds flights, and changes their own |
| Editor | Adds flights, and changes all of them |
| Owner | Does everything, and manages the members |

| Option | Variable | |
|---|---|---|
| `--data` | `DRONEREFLY_DATA` | Folder of the server, `data` by default |
| `--listen` | `DRONEREFLY_LISTEN` | Address and port, `127.0.0.1:8080` by default |
| `--name` | `DRONEREFLY_NAME` | Name shown to those who sign in |
| `--web-app` | `DRONEREFLY_WEB_APPS` | Other web apps that may sign in, separated by commas. That of the server's own address and app.dronerefly.com always may |
| `--dji-api-key` | `DJI_API_KEY` | For encrypted DJI logs that come without their keychains |

- **Libraries** are in `data/libraries`, each the same folder as in the desktop app. One program opens it at a time: stop the server before opening it elsewhere.
- **HTTPS**: the server speaks HTTP only. Anywhere but on your own computer, put a proxy with HTTPS in front, which passes the `Host` on.
- **A lost password**: an administrator makes a link for a new one, or `dronerefly-server account reset <name>` does.

The calls are at `/api/`, those of `dronerefly_library::wire`, and `dronerefly-library-remote` is their client.
