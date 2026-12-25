#!/usr/bin/env bash
# Set the key of the AI model the drivers use (drivers: in config.yaml).
#
#   docker/model-key.sh            asks for the key, without showing it
#   docker/model-key.sh --remove   takes the key away
#
# It goes in config/model.key, which only the gate container is given. The gate
# reads it at each request, so nothing has to be restarted.
set -euo pipefail
cd "$( dirname "${BASH_SOURCE[0]}" )/.."

FILE="$( pwd )/config/model.key"
if [ ! -e "$FILE" ]; then
	echo "ERROR: ${FILE} is not there yet. Run docker/run.sh first." >&2
	exit 1
fi

KEY=""
if [ "${1:-}" != "--remove" ]; then
	read -rsp "API key: " KEY
	echo ""
	if [ -z "$KEY" ]; then
		echo "Nothing was entered, so nothing was changed." >&2
		exit 1
	fi
fi

# Written in place: the container has this very file. It belongs to the
# container's group with no right for others, so a container writes it when
# this user may not.
if [ -w "$FILE" ]; then
	printf '%s' "$KEY" > "$FILE"
else
	IMAGE="$( docker ps --format '{{.Image}}' --filter "volume=${FILE}" | head -n 1 )"
	[ -n "$IMAGE" ] || { echo "ERROR: the gate container is not running. Run docker/run.sh first." >&2; exit 1; }
	printf '%s' "$KEY" | docker run --rm -i --network none --user 0:0 -v "${FILE}:/model.key" --entrypoint sh "$IMAGE" -c 'cat > /model.key'
fi
if [ -n "$KEY" ]; then
	echo "The key is set."
else
	echo "The key is removed."
fi
