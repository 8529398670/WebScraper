"""Lightpanda: runs a page's JavaScript without drawing it."""

import subprocess


def read( job ):
    done = subprocess.run(
        [
            "lightpanda" , "fetch" , "--dump" , "html" , "--http-proxy" , job.proxy,
            "--log-level" , "err" , "--wait-until" , "networkidle" , job.url,
        ],
        capture_output=True,
        timeout=job.left(),
    )
    if done.returncode != 0 or not done.stdout.strip():
        lines = done.stderr.decode( "utf-8" , "replace" ).strip().splitlines()
        raise RuntimeError( lines[ -1 ][ :300 ] if lines else f"lightpanda ended with {done.returncode}" )
    html = done.stdout.decode( "utf-8" , "replace" )
    return { "url": job.url , "status": None , "html": html , "notes": [] }
