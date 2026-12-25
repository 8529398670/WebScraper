#!/usr/bin/env bash
# Build the browser worker and try every method and task on our own test site.
#
#   scripts/worker_test.sh                 everything
#   scripts/worker_test.sh ocr crawl       only these methods and tasks
#
# All of it runs in Docker, on a network made for the test and removed after
# it. The test site is private, so the gate is told it may read that one host.
# The AI drivers talk to a stand-in for the model (worker/tests/model.py).
set -euo pipefail
cd "$( dirname "${BASH_SOURCE[0]}" )/.."

NAME="webscraper-worker-test"
IMAGE="webscraper-worker:test"
FOLDER="$( pwd )/.run/worker-test"

clean() {
	docker rm -f "${NAME}" "${NAME}-site" "${NAME}-model" "${NAME}-gate" >/dev/null 2>&1 || true
	docker volume rm "${NAME}-tasks" >/dev/null 2>&1 || true
	docker network rm "$NAME" >/dev/null 2>&1 || true
}
trap clean EXIT
clean

docker build --platform linux/amd64 --quiet -f docker/Dockerfile.worker -t "$IMAGE" . >/dev/null
mkdir -p "$FOLDER"
( umask 077; openssl rand -hex 32 > "${FOLDER}/worker.token" )
chmod 644 "${FOLDER}/worker.token"
printf 'test-key-only-the-gate-has' > "${FOLDER}/model.key"
chmod 644 "${FOLDER}/model.key"
cp worker/tests/*.py "$FOLDER/"

docker network create --internal "$NAME" >/dev/null
docker run -d --name "${NAME}-site" --network "$NAME" --network-alias site.test \
	-v "${FOLDER}:/tests:ro" --entrypoint python "$IMAGE" /tests/site.py 8000 >/dev/null
docker run -d --name "${NAME}-model" --network "$NAME" --network-alias model.test \
	-v "${FOLDER}:/tests:ro" --entrypoint python "$IMAGE" /tests/model.py 8000 >/dev/null

source docker/worker.sh
docker_restart=no docker_worker_memory=4g docker_worker_cpus=4
run_worker "$NAME" "$NAME" "$IMAGE" "${FOLDER}/worker.token" --at-once 3
run_gate "${NAME}-gate" "$NAME" "$IMAGE" "${FOLDER}/model.key" --allow-host site.test --base-url http://model.test:8000
for _ in $( seq 1 30 ); do
	docker exec "$NAME" python -c "import urllib.request; urllib.request.urlopen( 'http://127.0.0.1:8100/health' )" 2>/dev/null && break
	sleep 1
done
docker exec "$NAME" python -c "import urllib.request; print( urllib.request.urlopen( 'http://127.0.0.1:8100/health' ).read().decode() )"
STATUS=0
# The worker's only way out is the gate, which it cannot take the key from.
docker exec -i "$NAME" python - <<'EOF' || STATUS=1
import os , pathlib , socket , urllib.request
def reached( address ):
    try:
        socket.create_connection( address , 4 ).close()
        return True
    except OSError:
        return False
def through( url ):
    proxy = urllib.request.ProxyHandler( { "http": "http://gate:3128" , "https": "http://gate:3128" } )
    try:
        return urllib.request.build_opener( proxy ).open( url , timeout=10 ).status == 200
    except OSError:
        return False
results = {
    "no way out past the gate": not reached( ( "1.1.1.1" , 443 ) ),
    "the gate reaches the test site": through( "http://site.test:8000/plain" ),
    "the gate refuses the model's address": not through( "http://model.test:8000/" ),
    "the gate refuses its own model port": not through( "http://gate:3129/health" ),
    "the gate refuses the host's network": not through( "http://172.17.0.1/" ) and not through( "http://169.254.169.254/" ),
    "no key in the worker": not pathlib.Path( "/app/model.key" ).exists() and not any( "test-key" in value for value in os.environ.values() ),
}
for name , is_right in results.items():
    print( "ok  " if is_right else "FAIL" , name )
raise SystemExit( not all( results.values() ) )
EOF
docker run --rm --network "$NAME" -v "${FOLDER}:/tests:ro" --entrypoint python "$IMAGE" \
	/tests/check.py "http://${NAME}:8100" /tests/worker.token http://site.test:8000 "$@" || STATUS=$?
[ "$STATUS" -eq 0 ] || docker logs --tail 60 "$NAME" 2>&1 | grep -E "Error|error" | tail -20 || true
exit "$STATUS"
