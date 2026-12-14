#!/usr/bin/env python3
"""Download benchmark-only models. Never write to the installed model directory."""
import concurrent.futures
import hashlib
import json
from pathlib import Path
import sys
import urllib.request


def get_json(url):
    with urllib.request.urlopen(url, timeout=60) as response:
        return json.load(response)


def fetch(root, item):
    path = root / item['file']
    if path.exists() and hashlib.file_digest(path.open('rb'), 'sha256').hexdigest() == item['sha256']:
        print(f"Verified {path.name}", flush=True)
        return
    temporary = path.with_suffix(path.suffix + '.part')
    digest = hashlib.sha256()
    with urllib.request.urlopen(item['url'], timeout=180) as response, temporary.open('wb') as output:
        while block := response.read(1024 * 1024):
            output.write(block)
            digest.update(block)
    if temporary.stat().st_size != item['bytes'] or digest.hexdigest() != item['sha256']:
        raise RuntimeError(f"Size or checksum mismatch: {path.name}")
    temporary.replace(path)
    print(f"Downloaded and verified {path.name}", flush=True)


def main():
    root = Path(sys.argv[1]).resolve()
    root.mkdir(parents=True, exist_ok=True)
    whispers = [
        ('ggml-large-v3-turbo-q8_0.bin', 874188075, '317eb69c11673c9de1e1f0d459b253999804ec71ac4c23c17ecf5fbe24e259a1'),
        ('ggml-large-v3-turbo.bin', 1624555275, '1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69'),
        ('ggml-small.bin', 487601967, '1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b'),
    ]
    items = [dict(file=name, bytes=size, sha256=sha, url=f'https://huggingface.co/ggerganov/whisper.cpp/resolve/main/{name}')
             for name, size, sha in whispers]
    repo = 'handy-computer/parakeet-tdt-0.6b-v3-gguf'
    revision = get_json(f'https://huggingface.co/api/models/{repo}')['sha']
    files = get_json(f'https://huggingface.co/api/models/{repo}/tree/{revision}')
    model = next(f for f in files if f['path'] == 'parakeet-tdt-0.6b-v3-Q8_0.gguf')
    items.append(dict(file=model['path'], bytes=model['size'], sha256=model['lfs']['oid'],
                      revision=revision, url=f"https://huggingface.co/{repo}/resolve/{revision}/{model['path']}"))
    (root / 'downloads.json').write_text(json.dumps(items, indent=2) + '\n')
    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(lambda item: fetch(root, item), items))


if __name__ == '__main__':
    main()
