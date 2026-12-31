# Checking a Docker Compose file

## Experimental, not covered by the support matrix, no results published

For anyone who has a Docker Compose file and wants to know whether Hairspring could take it one day. `hairspring compose check`
answers every key that `docker compose config` prints for it. **That is all it does.** It can't pack or run your services, and no other part of
Hairspring can take a Compose file yet. The table below says what we plan to do with each key, and it may change.

The command is off by default, and no release has it. Build it from source:

```bash
cargo build -p hairspring-cli --features compose
```

## Using it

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
- The answer covers what `docker compose config` prints. It leaves out some keys whose value is zero or false, such as
  `mem_swappiness: 0`, so you get no answer for those.
- Only the path you mount is checked. Links inside a mounted folder aren't, and one of them may lead outside the project.

## The keys

Every key gets one of three answers: **taken**, **no effect** (the command prints a notice) or **refused**. A key that
`docker compose config` prints and that isn't in this table is refused.

| Key of a service | Answer | More |
|---|---|---|
| `image`, `command`, `entrypoint`, `working_dir`, `user`, `hostname`, `init`, `read_only`, `tmpfs` | taken | |
| `build` | no effect | run `docker compose build` first; its result will be used |
| `environment`, `env_file` | taken | A variable used in the file that has no value is an error. Names passed on without a value (`- TOKEN`) are left out, with a notice that counts them. So is an `env_file` with `required: false` that doesn't exist. An `env_file` outside the project folder is read, with a notice that names it |
| `depends_on` | taken | with `service_started`, `service_healthy` or `service_completed_successfully`. `restart: true` has no effect. `required: false` is refused |
| `healthcheck` | taken | `interval` and `start_interval` have no effect |
| `volumes` | taken: named and unnamed volumes, tmpfs, and files or folders of the project | A path outside the project folder is refused, and so are a link that leads out of it, a full path with `..` in it, a path that can't be read, and anything that is neither a file nor a folder, such as the Docker socket. A missing folder that Docker would create starts empty, with a notice |
| `volumes_from` | refused | |
| `networks` | taken: one network, with `aliases` | Several networks in use are refused: Hairspring cannot keep them apart, and joining them would hide a separation you asked for. Chosen addresses are refused too |
| `network_mode` | `none` is taken | anything else is refused |
| `container_name`, `profiles` | taken | |
| `extra_hosts` | taken | a name for `host-gateway` leads nowhere, with a notice |
| `secrets`, `configs` | taken | from an ordinary file or a variable with a value. **The file may be outside the project folder**, unlike a mount: you get a notice with its path. A missing file, a socket or a variable without a value is refused |
| `scale`, `deploy` | 1 copy is taken, more are refused | limits under `deploy.resources.limits` have no effect; anything else in `deploy` is refused |
| `ports`, `expose` | no effect | nothing outside can connect |
| `restart` | no effect | |
| `tty`, `stdin_open` | no effect | services run without a terminal, and nothing can be typed to them |
| `mem_limit`, `pids_limit`, `ulimits` | no effect | Java chooses its heap size from the memory limit, so give a Java service `-Xmx` |
| `cpus`, `cpu_shares`, `cpuset` | no effect | |
| `stop_signal`, `stop_grace_period`, `logging`, `labels`, `pull_policy`, `dns` | no effect | |
| `platform` | `linux/amd64` has no effect | anything else is refused |
| `cap_drop`, `security_opt` | no effect | the service would have more rights than it has in production |
| `privileged`, `cap_add`, `devices`, `gpus`, `sysctls` | refused | |
| `pid`, `ipc` | refused | |
| `develop`, and any key that starts with `x-` | not used | one notice for the whole file |

At the top of the file, `networks`, `volumes`, `secrets` and `configs` are refused when they are `external`, and `networks` and `volumes` when they
have driver options or a driver other than Docker's ordinary one.
