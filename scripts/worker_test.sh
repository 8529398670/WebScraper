#!/usr/bin/env bash
# Build the browser worker and read our own test site with every method.
#
#   scripts/worker_test.sh                 everything
#   scripts/worker_test.sh ocr desktop     only these methods
#
# Both run in Docker, on a network made for the test and removed after it. The
# test site is private, so the worker is told it may read that one host.
set -euo pipefail
cd "$( dirname "${BASH_SOURCE[0]}" )/.."

NAME="webscraper-worker-test"
IMAGE="webscraper-worker:test"
FOLDER="$( pwd )/.run/worker-test"

clean() {
	docker rm -f "${NAME}" "${NAME}-site" >/dev/null 2>&1 || true
	docker network rm "$NAME" >/dev/null 2>&1 || true
}
trap clean EXIT
clean

docker build --platform linux/amd64 --quiet -f docker/Dockerfile.worker -t "$IMAGE" . >/dev/null
mkdir -p "$FOLDER"
( umask 077; openssl rand -hex 32 > "${FOLDER}/worker.token" )
chmod 644 "${FOLDER}/worker.token"
cp worker/tests/*.py "$FOLDER/"

docker network create "$NAME" >/dev/null
docker run -d --name "${NAME}-site" --network "$NAME" --network-alias site.test \
	-v "${FOLDER}:/tests:ro" --entrypoint python "$IMAGE" /tests/site.py 8000 >/dev/null

source docker/worker.sh
docker_restart=no docker_worker_memory=4g docker_worker_cpus=4
run_worker "$NAME" "$NAME" "$IMAGE" "${FOLDER}/worker.token" --allow-host site.test --at-once 3
for _ in $( seq 1 30 ); do
	docker exec "$NAME" python -c "import urllib.request; urllib.request.urlopen( 'http://127.0.0.1:8100/health' )" 2>/dev/null && break
	sleep 1
done
docker exec "$NAME" python -c "import urllib.request; print( urllib.request.urlopen( 'http://127.0.0.1:8100/health' ).read().decode() )"
STATUS=0
docker run --rm --network "$NAME" -v "${FOLDER}:/tests:ro" --entrypoint python "$IMAGE" \
	/tests/check.py "http://${NAME}:8100" /tests/worker.token http://site.test:8000 "$@" || STATUS=$?
[ "$STATUS" -eq 0 ] || docker logs --tail 60 "$NAME" 2>&1 | grep -E "Error|error" | tail -20 || true
exit "$STATUS"
