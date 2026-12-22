#!/bin/sh
# Lets a container and a service run out of memory, and checks what whykilled says. Only for CI.
# shellcheck disable=SC2024 # out.txt belongs to us
set -eu
[ "${CI:-}" = true ] || { echo "Only for CI"; exit 2; }
bin=$(realpath "$1")
sudo "$bin" --since "1 min ago" && echo "ok: nothing yet"

docker run --name hungry --memory 60m --memory-swap 60m python:3-alpine python3 -c 'x = []
while True: x.append(bytearray(1000000))' && exit 1
echo "docker: exit code $(docker inspect hungry --format '{{.State.ExitCode}}')"
sleep 2
sudo "$bin" --since "2 min ago" python > out.txt && exit 1
cat out.txt
grep -q 'the container [0-9a-f]* reached its limit of 60 MB' out.txt
id=$(sed -n 's/.*the container \([0-9a-f]*\) reached.*/\1/p' out.txt | head -n 1)
[ "$(docker ps -a --filter "id=$id" --format '{{.Names}}')" = hungry ]

sudo systemd-run --wait --unit hungry -p MemoryMax=50M -p MemorySwapMax=0 python3 -c 'x = []
while True: x.append(bytearray(1000000))' || true
sleep 2
sudo "$bin" --since "2 min ago" > out.txt && exit 1
cat out.txt
grep -q 'the service hungry.service reached its limit of 50 MB' out.txt

sudo dmesg -T | "$bin" --file - | grep -q 'the container'
sudo dmesg | "$bin" --file - | grep -q 'the container'
echo "all as expected"
