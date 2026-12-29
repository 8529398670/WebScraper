# The containers beside the app's own. Sourced by docker/lib.sh and
# scripts/worker_test.sh.
#
#   <app>-worker  the browsers and download tools (docker/Dockerfile.worker)
#   <app>-search  the search engine, SearXNG (docker/searxng.yml)
#   <app>-gate    the only way out for those two (worker/gate.py): public
#                 addresses, and the AI model, whose key only the gate has
#
# They share a network with the app that Docker gives no route out of.

# run_worker <container> <network> <image> <token file> [worker options...]
#
# It is given nothing of the app's: no data directory, no config, no key. It
# publishes no port. Its volume holds unfinished tasks and nothing to back up.
# Chrome's own sandbox needs user namespaces, which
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
		-v "${container}-tasks:/tasks" \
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

# run_gate <container> <network> <image> <model key file> [gate options...]
#
# It is on Docker's own bridge as well, which is its way out.
run_gate() {
	local container="$1" network="$2" image="$3" key="$4"
	shift 4
	docker run -d \
		--name "$container" \
		--platform linux/amd64 \
		--restart "$docker_restart" \
		--stop-timeout 5 \
		-v "${key}:/app/model.key:ro" \
		--read-only \
		--cap-drop ALL \
		--security-opt no-new-privileges:true \
		--pids-limit 128 \
		--memory 256m \
		--cpus 1 \
		--no-healthcheck \
		--entrypoint python \
		"$image" -m worker.gate "$@" >/dev/null
	docker network connect --alias gate --gw-priority -1 "$network" "$container"
}

# Pinned, so an update is a change to this file.
SEARCH_IMAGE="searxng/searxng@sha256:12a3ae4fb007c08a874606c05d9ba6d1a54e071c7dd1774c7929b3a4e53c8464"

# run_search <container> <network>
run_search() {
	docker run -d \
		--name "$1" \
		--network "$2" \
		--restart "$docker_restart" \
		--stop-timeout 5 \
		--user 977:977 \
		-e "SEARXNG_SECRET=$( od -An -N32 -tx1 /dev/urandom | tr -d ' \n' )" \
		-e "GRANIAN_HOST=0.0.0.0" \
		-v "$( pwd )/docker/searxng.yml:/etc/searxng/settings.yml:ro" \
		--read-only \
		--tmpfs "/tmp:rw,noexec,nosuid,nodev,mode=1777,size=64m" \
		--tmpfs "/var/cache/searxng:rw,noexec,nosuid,nodev,mode=1777,size=64m" \
		--cap-drop ALL \
		--security-opt no-new-privileges:true \
		--pids-limit 256 \
		--memory 512m \
		--cpus 1 \
		"$SEARCH_IMAGE" >/dev/null
}

WORKER_TOKEN="$( pwd )/config/worker.token"
MODEL_KEY="$( pwd )/config/model.key"

WORKER_DOCKERFILE="docker/Dockerfile.worker"
WORKER_LIBS="webscraper-worker-libs"

# worker_libs prints the name of the image that holds the browsers and
# libraries. Its tag is a hash of everything that image is made from, so a
# change to any of it is a new image and anything else is not.
worker_libs() {
	local hash files
	# Written out, not a pattern: machines sort those differently, and another
	# order is another hash.
	files=(
		worker/requirements-camoucat.txt worker/requirements.txt
		worker/node/package-lock.json worker/node/package.json
	)
	hash="$( { sed '/^FROM \${LIBS}/,$d' "$WORKER_DOCKERFILE"; cat "${files[@]}"; } | git hash-object --stdin )"
	echo "${WORKER_LIBS}:${hash:0:16}"
}

# build_worker builds the image: the code on top of the browsers and
# libraries, which are installed only when their list has changed. It changes nothing that runs, so a failure
# leaves the app as it was. Needs the docker_* values (build_image).
build_worker() {
	local libs old
	libs="$( worker_libs )"
	if ! docker image inspect "$libs" >/dev/null 2>&1; then
		echo "Installing the worker's browsers and libraries, ${libs} (several minutes)..."
		docker build --platform linux/amd64 -f "$WORKER_DOCKERFILE" --target libs -t "$libs" .
	fi
	echo "Building the browser worker from ${WORKER_DOCKERFILE}..."
	docker build --platform linux/amd64 -f "$WORKER_DOCKERFILE" --build-arg "LIBS=${libs}" -t "${docker_image}-worker:latest" .
	old="$( docker image ls --format '{{.Repository}}:{{.Tag}}' "$WORKER_LIBS" | grep -vxF "$libs" || true )"
	[ -z "$old" ] || printf '%s\n' "$old" | xargs docker image rm >/dev/null 2>&1 || true
	if [ ! -s "$WORKER_TOKEN" ]; then
		( umask 077; od -An -N32 -tx1 /dev/urandom | tr -d ' \n' > "$WORKER_TOKEN" )
	fi
	# Empty until docker/model-key.sh fills it. It must be there to be mounted.
	[ -e "$MODEL_KEY" ] || ( umask 077; : > "$MODEL_KEY" )
	# As secret.key: the container's group may read them, and nobody else.
	docker run --rm --user 0:0 -v "${WORKER_TOKEN}:/worker.token" -v "${MODEL_KEY}:/model.key" --entrypoint sh "$IMAGE_ID" \
		-c 'chgrp 10001 /worker.token /model.key && chmod 640 /worker.token /model.key' >/dev/null 2>&1 || true
	docker image inspect "$SEARCH_IMAGE" >/dev/null 2>&1 || docker pull --quiet "$SEARCH_IMAGE"
}

# start_worker replaces the containers beside the app. It works without them, with
# plain requests only, so a worker that will not start is a warning.
start_worker() {
	local name="${docker_container}-worker" network="${docker_container}-inside" state="" options=()
	docker network inspect "$network" >/dev/null 2>&1 || docker network create --internal "$network" >/dev/null
	stop_worker
	echo "Starting ${docker_container}-gate, ${docker_container}-search and ${name}..."
	[ -z "$drivers_base_url" ] || options=( --base-url "$drivers_base_url" )
	run_gate "${docker_container}-gate" "$network" "${docker_image}-worker:latest" "$MODEL_KEY" --provider "$drivers_provider" --model-requests-per-hour "$drivers_requests_per_hour" ${options[@]+"${options[@]}"}
	run_search "${docker_container}-search" "$network"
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
	docker rm -f "${docker_container}-worker" "${docker_container}-search" "${docker_container}-gate" >/dev/null 2>&1 || true
}
