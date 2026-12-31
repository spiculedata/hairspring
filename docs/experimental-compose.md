# Checking and packing a Docker Compose project

## Experimental, not covered by the support matrix, no results published

For anyone who has a Docker Compose file and wants to know whether Hairspring could take it one day. There are two commands:

- `hairspring compose check` answers every key that `docker compose config` prints for the file.
- `hairspring compose pack` copies the project's images, files and settings into one file.

**That is all they do.** No part of Hairspring can run a packed project yet. The tables below may change, and so may the
format of the file.

The commands are off by default, and no release has them. Build them from source:

```bash
cargo build -p hairspring-cli --features compose
```

## Checking a file

You need Docker with its Compose plugin. The Docker engine doesn't have to be running.

```bash
hairspring compose check compose.yaml
```

- Name the file. It must be on this computer: an address is refused. For several files, name them all in Docker's order. `compose.override.yaml` is read only if you name it.
- `--profile NAME` also takes the services of that profile. Services whose profile wasn't chosen aren't looked at, and a notice
  names them. Docker takes profiles from the variable `COMPOSE_PROFILES` too, here or in `.env`.
- `--env-file FILE` reads variables from that file instead of from `.env` in the project folder.

For a file with a database and a web service, where the web service has `ports` and `shm_size`, it prints:

```text
notice: service web: `ports` has no effect: nothing outside can connect. Services reach each other without it
error: service web: `shm_size` is not supported: this command has no rule for it
1 thing in this project is refused.
```

| Exit status | Meaning |
|---|---|
| 0 | No key is refused. There may be notices |
| 2 | Something is refused, a variable has no value, or Docker doesn't accept the file |

The command runs `docker compose config` up to three times, or four if a secret or config comes from a variable. That fills in variables and joins files. It starts no container, and it
doesn't build or pull an image.

- **Nothing is fetched.** A file with an `include` or `extends` that names a Git or OCI address is refused. The command turns off
  Compose's own settings for this (`COMPOSE_EXPERIMENTAL_GIT_REMOTE` and `COMPOSE_EXPERIMENTAL_OCI_REMOTE`). We tried it with Compose
  2.40.3 only.
- **Docker's own messages aren't shown**, because they can quote a password. You get the kind of problem, with a file and a line where
  that's safe. To see Docker's words, run `docker compose config` with the same files.
- **Values and names of variables aren't shown either.** A variable without a value is given by its line. If your password has a `$`
  in it, write `$$`: Compose reads `abc$secret` as `abc` and a variable called `secret`. Paths from your file are shown.
- **Docker gets 30 seconds** for each run and may print up to 8 MiB. After that the command stops it and ends with 2. The memory
  that Docker uses isn't limited, so be careful with a file from somebody you don't trust.
- **Ctrl-C stops Docker too.** If another signal ends `hairspring`, such as SIGTERM, a Docker that hangs may be left running.

**What a 0 doesn't tell you**

- The images weren't looked at. They may be missing, too large, made for another processor, or need the internet when they start.
- `compose pack` looks further and can still refuse the project: at the images, and at how the settings fit together.
- The answer covers what `docker compose config` prints. It leaves out some keys whose value is zero or false, such as
  `mem_swappiness: 0`, so you get no answer for those.
- Only the path you mount is checked. Links inside a mounted folder aren't followed. They are packed as links, and one that leads
  outside the folder leads nowhere, or to something else, in the service.

## Packing a project

**The file holds the values of your services' variables and secrets, readable by anyone who has the file.** Use test passwords
only. The file is made with mode 0600, so other users of your computer can't read it.

You need everything that `check` needs, and:

- The Docker engine has to be running.
- Every image has to be on this computer, for `linux/amd64`. The command never builds or pulls one. On a Mac with an Apple
  processor, Docker usually has images for `linux/arm64`; the error names the command that gets the right one.
- One service has to be the test. It starts when the others are ready, and says with its exit status whether all is well.

```bash
hairspring compose pack compose.yaml --profile test --test check -o shop.hspack
```

`--test` and `-o` are required. `--profile` and `--env-file` are those of `check`. For a project with a web server, a small database
stand-in and a test, it printed this (notices left out):

```text
reading image 1 of 2: busybox:1.36.1
reading image 2 of 2: caddy:2.8.4-alpine
packed 3 services, 2 images, 55 MiB of files. The files need a `memory_mib` of at least 256; what the services use comes on top.
The file holds the values of your services' variables and secrets. Use test passwords only.
```

The machine will have no disk, so all files have to fit in its memory. `memory_mib` is the setting for that memory in a
Hairspring target. The figure counts the files only: what your services allocate and write needs more. When it matters
how well the files compress, a second, higher figure is given for files that don't.

| Exit status | Meaning |
|---|---|
| 0 | The file was written |
| 2 | There is no file. Something is refused or missing, or the output file was there already: it is never written over |
| 130 | You pressed Ctrl-C. There is no file |

**What it does with Docker.** To read an image's files, the command creates a container from it, exports it and removes it. The
container is never started. It removes only containers that carry its own mark, also after an error.

After Ctrl-C the command says `stopping, removing the container`, and ends when that is done. Pressing it again changes nothing. When Docker is busy
making the container, this can take a while, at most about 10 minutes. If the command is killed (SIGTERM, SIGKILL) or
Docker stops answering, a container can stay behind. Find it with
`docker ps -a --filter label=hairspring.compose.pack` and remove it with `docker rm --volumes`. A folder called
`.hairspring-pack-` and a number can stay behind beside the output file too. **It can hold the values of variables and secrets**, so delete it. The output
file gets its name only once it is whole.

**What is kept of the files**

- Owners (as numbers), modes, times, links and hard links are kept. The files that Docker adds to every container get the time at
  which the image was made. The same images, files and settings give the same bytes.
- Devices and FIFOs are left out, and sockets in a mounted folder, with a notice.
- File capabilities are lost, with a notice that names the files. A service that isn't root may need one, for example to listen
  on a port below 1024.
- A mounted folder is copied as it is now, with everything in it. On a Mac, files you own have your number there (often 501), and a service that isn't root may not
  be able to write to them.
- A secret or config from a file keeps the mode of that file, as with Docker Compose; a `mode` in the Compose file has no effect on it, with a notice.
  One from a variable has the mode 0444, or its `mode`. Both belong to root unless `uid` or `gid` say otherwise. You get a notice when that
  means that the service may not read it. One can be up to 1 MiB.
- When a service mounts a folder and also something inside it, these are separate copies. With Docker, what is written to one is seen in the
  other. You get a notice when a service can write to one of them.

**How the settings become one**

- Command, entrypoint, variables, folder, user and health check of the image are used where your file sets none, by Docker's rules. A
  user's name is looked up in the image. Without values of their own, `PATH` and `HOME` get the ones Docker gives. `HOSTNAME` is the
  service's `hostname`, or else the service's name (with Docker it is a part of the container's id).
- Services start in the order of `depends_on`. One that is waited for with `service_healthy` needs a health check. Nothing may wait
  for the test.
- A service without a health check counts as ready as soon as it has started, with a notice.
- A volume starts with what the image has at that place, as with Docker. Two volumes with the same `name` are one.
- Services find each other by service name, `container_name`, aliases, `hostname`, and the name that Compose gives a container, such as `shop-web-1`.
- `HAIRSPRING_SEED` and `HAIRSPRING_PROC` belong to Hairspring, and a service that sets one is refused. The test may set
  `HAIRSPRING_SEED`, so that the same file works with Docker alone: that value isn't packed, and each run gives it the seed.
- Nothing can be mounted over `/`, `/dev`, `/proc`, `/sys`, `/etc/hosts`, `/etc/hostname` or `/etc/resolv.conf`.

**The most there can be:** 32 services, 16 networks, 4096 arguments and variables in all, 512 mounts, secrets and configs in all,
64 groups for a user, 256 `extra_hosts` in all, and files that fit in 3072 MiB of memory.

## The keys

Every key gets one of three answers: **taken**, **no effect** (the command prints a notice) or **refused**. A key that
`docker compose config` prints and that isn't in this table is refused.

| Key of a service | Answer | More |
|---|---|---|
| `image`, `command`, `entrypoint`, `working_dir`, `user`, `hostname`, `init`, `read_only` | taken | |
| `tmpfs` | taken | with `ro`, `size` (in bytes, or with k, m, g or t) and `mode`. Any other option has no effect, with a notice |
| `build` | no effect | run `docker compose build` first; its result will be used |
| `environment`, `env_file` | taken | A variable used in the file that has no value is an error. Names passed on without a value (`- TOKEN`) are left out, with a notice that counts them. So is an `env_file` with `required: false` that doesn't exist. An `env_file` outside the project folder is read, with a notice that names it |
| `depends_on` | taken | with `service_started`, `service_healthy` or `service_completed_successfully`. `restart: true` has no effect. `required: false` is refused |
| `healthcheck` | taken | Health is checked about once a second. `interval` times `retries` is added to `start_period`, so that a service gets as long to become healthy as with Docker. `start_interval` has no effect |
| `volumes` | taken: named and unnamed volumes, tmpfs, and files or folders of the project | A path outside the project folder is refused, and so are a link that leads out of it, a full path with `..` in it, a path that can't be read, and anything that is neither a file nor a folder, such as the Docker socket. A missing folder that Docker would create starts empty, with a notice |
| `volumes_from` | refused | |
| `networks` | taken: one or several, with `aliases` | Chosen addresses are refused |
| `network_mode` | `none` is taken | anything else is refused |
| `container_name`, `profiles` | taken | |
| `extra_hosts` | taken | with a plain address. The name `host-gateway` leads nowhere, with a notice |
| `secrets`, `configs` | taken | from an ordinary file or a variable with a value. **The file may be outside the project folder**, unlike a mount: you get a notice with its path. A missing file, a socket or a variable without a value is refused. `uid` and `gid` must be numbers |
| `scale`, `deploy` | 1 copy is taken, more are refused | `deploy.resources.limits.memory` is taken as `mem_limit` is, and the other limits have no effect; anything else in `deploy` is refused |
| `ports`, `expose` | no effect | nothing outside can connect |
| `restart` | no effect | |
| `tty`, `stdin_open` | no effect | services run without a terminal, and nothing can be typed to them |
| `mem_limit` | taken | with a notice: the files that the service writes count towards the limit, because all files are in memory. It may need a higher limit than with Docker. A program may not see the limit from inside, so give a Java service `-Xmx` too |
| `pids_limit`, `ulimits` | no effect | |
| `cpus`, `cpu_shares`, `cpuset` | no effect | |
| `stop_signal`, `stop_grace_period`, `logging`, `labels`, `pull_policy`, `dns` | no effect | |
| `platform` | `linux/amd64` has no effect | anything else is refused |
| `cap_drop`, `security_opt` | no effect | the service would have more rights than it has in production |
| `privileged`, `cap_add`, `devices`, `gpus`, `sysctls` | refused | |
| `pid`, `ipc` | refused | |
| `develop`, and any key that starts with `x-` | not used | one notice for the whole file |

At the top of the file, `networks`, `volumes`, `secrets` and `configs` are refused when they are `external`, and `networks` and `volumes` when they
have driver options or a driver other than Docker's ordinary one.
