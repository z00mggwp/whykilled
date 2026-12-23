> **Note:** This project is no longer actively developed. The code and releases stay available.

# whykilled

[![CI](https://github.com/z00mggwp/whykilled/actions/workflows/ci.yml/badge.svg)](https://github.com/z00mggwp/whykilled/actions/workflows/ci.yml)

Your program is gone, and all you get is `Killed` or exit code 137. Linux did write down why, in about 60 lines for experts. This tells you in five:

```console
$ sudo whykilled
2026-12-22 05:12:01+0000  python3 (48213) was killed. It used 49 MB.
  Why:   the container 3f4e5a6b7c8d reached its limit of 50 MB. More memory in the computer does not change that.
  Used:  python3 49 MB, sh 1.0 MB
  Helps: docker ps -a --filter id=3f4e5a6b7c8d shows its name. Raise --memory, or mem_limit in the compose file.
         If it grows again to any limit, the program leaks or needs a setting (Java: -XX:MaxRAMPercentage, Node.js: --max-old-space-size).
```

When the whole computer was full, it also says who really used the memory. The program that dies is often not the one with the problem.

## Install

One file for every Linux, without dependencies:

```sh
curl -fLo whykilled https://github.com/z00mggwp/whykilled/releases/latest/download/whykilled-$(uname -m)
chmod +x whykilled
sudo ./whykilled
```

Or `cargo install --git https://github.com/z00mggwp/whykilled`

## Use

```sh
sudo whykilled                       # the last 7 days
sudo whykilled python                # only programs with "python" in the name
sudo whykilled --since "1 hour ago"
whykilled --file kernel.log          # a log from another computer, or - for standard input
```

The exit code is 0 when nothing was killed, 1 when something was, and 2 when the log could not be read. `sudo` is needed because most systems show the kernel log only to administrators. It only reads.

## What it knows

- The memory killer of the kernel, for the whole computer and for the limits of Docker, Podman, Kubernetes and systemd services
- systemd-oomd, which ends programs early on Ubuntu and Fedora desktops, and earlyoom
- The journal, `dmesg` and `dmesg -T`

In CI, [tests/real.sh](tests/real.sh) lets a real container and a real service run out of memory and checks the answer.

## What it cannot see

- **SIGKILL from somebody else:** `kill -9`, `docker kill`, or `docker stop` when a program does not end within 10 seconds. That also gives 137, but nobody writes it down.
- **Inside a container** there is no kernel log. Run it on the host. In Kubernetes, that is the node.
- Memory in a log from a computer with another page size, such as some ARM servers, is wrong with `--file`. On the computer itself it is right.

## Contributing

Your log is not understood? Please open an issue with the lines around "Killed process". Remove names that are private. See [CONTRIBUTING.md](CONTRIBUTING.md).

MIT license.
