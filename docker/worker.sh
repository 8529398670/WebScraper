# The browser worker's container (docker/Dockerfile.worker). Sourced by
# docker/lib.sh and scripts/worker_test.sh.

# run_worker <container> <network> <image> <token file> [worker options...]
#
# It is given nothing of the app's: no data directory, no config, no key. It
# publishes no port. Chrome's own sandbox needs user namespaces, which
# docker/worker-seccomp.json allows and Docker's default profile does not.
run_worker() {
	local container="$1" network="$2" image="$3" token="$4"
	shift 4
	docker run -d \
		--name "$container" \
		--network "$network" \
		--platform linux/amd64 \
		--restart "$docker_restart" \
		--stop-timeout 10 \
		--init \
		-v "${token}:/app/worker.token:ro" \
		--read-only \
		--tmpfs "/tmp:rw,exec,nosuid,nodev,mode=1777,size=2g" \
		--shm-size 1g \
		--cap-drop ALL \
		--security-opt no-new-privileges:true \
		--security-opt "seccomp=docker/worker-seccomp.json" \
		--pids-limit 2048 \
		--memory "$docker_worker_memory" \
		--cpus "$docker_worker_cpus" \
		"$image" "$@" >/dev/null
}

WORKER_TOKEN="$( pwd )/config/worker.token"

# build_worker builds the image. It changes nothing that runs, so a failure
# leaves the app as it was. Needs the docker_* values (build_image).
build_worker() {
	echo "Building the browser worker from docker/Dockerfile.worker (the first time takes several minutes)..."
	docker build --platform linux/amd64 -f docker/Dockerfile.worker -t "${docker_image}-worker:latest" .
	if [ ! -s "$WORKER_TOKEN" ]; then
		( umask 077; od -An -N32 -tx1 /dev/urandom | tr -d ' \n' > "$WORKER_TOKEN" )
	fi
	# As secret.key: the container's group may read it, and nobody else.
	docker run --rm --user 0:0 -v "${WORKER_TOKEN}:/worker.token" --entrypoint sh "$IMAGE_ID" \
		-c 'chgrp 10001 /worker.token && chmod 640 /worker.token' >/dev/null 2>&1 || true
}

# start_worker replaces the worker's container. The app works without it, with
# plain requests only, so a worker that will not start is a warning.
start_worker() {
	local name="${docker_container}-worker" network="${docker_container}-net" state=""
	docker network inspect "$network" >/dev/null 2>&1 || docker network create "$network" >/dev/null
	docker rm -f "$name" >/dev/null 2>&1 || true
	echo "Starting ${name}..."
	run_worker "$name" "$network" "${docker_image}-worker:latest" "$WORKER_TOKEN"
	for _ in $( seq 1 30 ); do
		state="$( docker exec "$name" python -c "import urllib.request; urllib.request.urlopen( 'http://127.0.0.1:8100/health' ); print( 'ok' )" 2>/dev/null || true )"
		[ "$state" = "ok" ] && return 0
		sleep 1
	done
	echo "WARNING: ${name} is not answering, so only plain requests are made. Its last log lines:" >&2
	docker logs --tail 20 "$name" 2>&1 | sed 's/^/         /' >&2
}

stop_worker() {
	docker rm -f "${docker_container}-worker" >/dev/null 2>&1 || true
}
