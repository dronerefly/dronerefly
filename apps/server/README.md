# dronerefly-server

Shares libraries of flights between several people, on a server of one's own. In the making. Its own address opens the web app, already on its libraries. The desktop app and app.dronerefly.com open them with “Connect to a server…”, in the menu under the name of the library. From app.dronerefly.com, the server must be reached by HTTPS.

## Install it with Docker

The image has the server and the web app, for Intel, AMD and ARM processors. Until it is published, build it from the root of the repository:

```sh
docker build -f apps/server/Dockerfile -t dronerefly-server .
```

Then, in a folder of its own with [`compose.yaml`](compose.yaml):

```sh
mkdir data backup
sudo chown 65532 data backup    # on Linux: the user of the server, who has no other right
docker compose up -d
docker compose logs             # the code of the first start
```

Open `http://<address of the computer>:8080/setup` with that code. The accounts, the logs and all the rest are in `data`. A computer with 1 GB of memory is enough: large logs wait for their turn on the disk.

**On the internet**, take [`compose.https.yaml`](compose.https.yaml) in place of it. [Caddy](https://caddyserver.com) gets the certificate of your domain, which must lead to the computer, with the ports 80 and 443 open:

```sh
echo DOMAIN=flights.example.com > .env
echo COMPOSE_FILE=compose.https.yaml >> .env
docker compose up -d
```

| To | |
|---|---|
| Back up, while it runs | `docker compose exec dronerefly dronerefly-server backup /backup` |
| Put a backup back | `docker compose down`, move `data` away, `sudo cp -a backup data`, then `docker compose up -d` |
| Give a new password | `docker compose exec dronerefly dronerefly-server account reset <name>` |
| Update | Build the new image, or pull it, then `docker compose up -d` |

## Run it from the sources

```sh
cargo xtask server
```

It builds the web app with [trunk](https://trunkrs.dev), then runs the server with it. That build is made to be fast: `cargo xtask server --release` makes the small one to give to others. The options below go after it: `cargo xtask server --data data`.

## Use it

The first time, the server writes a code. Open `http://127.0.0.1:8080/setup` with it: three steps make the account that manages the server, the first library, and an invitation for its first member, which is a link to pass on. It tells who it is for, by a name or an email. The server sends no email itself: “Write an email” opens one in your own program.

| Role | |
|---|---|
| Reader | Sees all the flights |
| Contributor | Adds flights, and changes their own |
| Editor | Adds flights, and changes all of them |
| Owner | Does everything, and manages the members |

The web app is at `/`, for those who are signed in only. What manages the server is at `/manage`, one click away in the menu named after the server:

| Page | For | |
|---|---|---|
| Libraries | Owners, administrators | The members, the invitations and the name of those they manage |
| People | Administrators | The accounts: their roles, a new password, blocking or removing them |
| Server | Administrators | What it holds, its last backup, and its settings: name, DJI key, largest log, other web apps |
| My account | Everyone | Their role in each library, their devices and their password |

| Option | Variable | |
|---|---|---|
| `--data` | `DRONEREFLY_DATA` | Folder of the server, `data` by default |
| `--app` | `DRONEREFLY_APP` | Folder of the web app, as trunk builds it. Without it, the server has its pages alone |
| `--listen` | `DRONEREFLY_LISTEN` | Address and port, `127.0.0.1:8080` by default |
| `--name` | `DRONEREFLY_NAME` | Name shown to those who sign in |
| `--web-app` | `DRONEREFLY_WEB_APPS` | Other web apps that may sign in, separated by commas. That of the server's own address and app.dronerefly.com always may |
| `--dji-api-key` | `DJI_API_KEY` | For encrypted DJI logs that come without their keychains. Those opened in the web app without being imported use it too |

- **The settings of the pages** count at once, and are kept in `data/server.db`, the DJI key as it is. One given as an option or a variable wins, and can't be changed in the pages.
- **Libraries** are in `data/libraries`, each the same folder as in the desktop app. One program opens it at a time: stop the server before opening it elsewhere.
- **HTTPS**: the server speaks HTTP only. Anywhere but on your own computer, put a proxy with HTTPS in front, which passes the `Host` on.
- **A lost password**: an administrator makes a link for a new one, or `dronerefly-server account reset <name>` does.

## Backups

```sh
dronerefly-server --data data backup /mnt/backup/dronerefly
```

It copies the accounts and all the libraries while the server runs, with nothing to stop. Give it a folder of another disk. The next times, only the new logs are copied, and the flights erased for good go. It ends with an error when something couldn't be copied, and says what: have it run each night by `cron`, or what your system has for that. `--library club` copies one library alone.

- **Putting it back**: stop the server, move its folder away, copy the backup in its place, and start. The accounts, the devices signed in, the libraries and the settings are as they were.
- **One library** of the backup, in `libraries/`, opens in the desktop app as any other. Open a copy of it.
- **Keep it private**: it has the hashes of the passwords and the DJI key.
- **By a plain copy** of the folder of the server: only while it is stopped.
- **Each day**, before the first change, the databases are also copied beside themselves, in `data/backups` and in the `backups` of each library, for 7 days. It helps after a mistake, not when the disk breaks.

The calls are at `/api/`, those of `dronerefly_library::wire`, and `dronerefly-library-remote` is their client.
