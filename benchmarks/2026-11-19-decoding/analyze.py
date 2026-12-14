#!/usr/bin/env python3
"""Join native stage timings and matched recognition results; score synthetic references."""
import csv
import json
from pathlib import Path
import re
import statistics as stats
import sys

root = Path(sys.argv[1])
out = Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)
manifest = {case['id']: case for case in json.loads((root / 'corpus/manifest.json').read_text())}
rows = list(csv.DictReader((root / 'results.tsv').open(), delimiter='\t'))
profiles = {}
last_failures = [0, 0]
for run, block in re.findall(r'^PROFILE (\w+)\n(.*?)^END_PROFILE', (root / 'profile.log').read_text(), re.M | re.S):
    failures = list(map(int, re.search(r'fallbacks =\s*(\d+) p /\s*(\d+) h', block).groups()))
    stages = {name: float(value) for name, value in re.findall(r'(mel|sample|encode|decode|batchd|prompt) time =\s*([\d.]+) ms', block)}
    stages['fallback_p'] = failures[0] - last_failures[0]
    stages['fallback_h'] = failures[1] - last_failures[1]
    stages['encode_runs'] = int(re.search(r'encode time =[^\n]+?/\s*(\d+) runs', block)[1])
    last_failures = failures
    if run != 'warmup': profiles[int(run)] = stages

def words(text):
    return re.findall(r'[^\W_]+', text.lower(), re.UNICODE)

def edit_distance(a, b):
    previous = list(range(len(b) + 1))
    for i, word in enumerate(a, 1):
        current = [i]
        for j, other in enumerate(b, 1):
            current.append(min(current[-1]+1, previous[j]+1, previous[j-1]+(word != other)))
        previous = current
    return previous[-1]

for row in rows:
    row['run'], row['repeat'] = int(row['run']), int(row['repeat'])
    row['wall_ms'], row['audio_seconds'] = float(row['wall_ms']), float(row['audio_seconds'])
    row.update(profiles[row['run']])
    reference = words(manifest[row['clip']]['reference'])
    hypothesis = words(row['text'])
    row['reference_words'] = len(reference)
    row['word_errors'] = edit_distance(reference, hypothesis)
    row['wer'] = row['word_errors'] / len(reference)

assert len(rows) == 128, f'Incomplete benchmark: {len(rows)} of 128 runs'
assert len({(r['clip'], r['variant'], r['repeat']) for r in rows}) == len(rows)
baseline = {(r['clip'],r['repeat']): r for r in rows if r['variant'] == 'baseline'}
summary = {}
for variant in ['baseline', 'text_only', 'no_fallback', 'both']:
    group = [r for r in rows if r['variant'] == variant]
    base = [baseline[(r['clip'],r['repeat'])] for r in group]
    summary[variant] = dict(
        runs=len(group), mean_ms=stats.mean(r['wall_ms'] for r in group),
        median_ms=stats.median(r['wall_ms'] for r in group), max_ms=max(r['wall_ms'] for r in group),
        weighted_wer=sum(r['word_errors'] for r in group)/sum(r['reference_words'] for r in group),
        reduction_pct=100*(1-sum(r['wall_ms'] for r in group)/sum(r['wall_ms'] for r in base)),
        mean_saved_ms=stats.mean(b['wall_ms']-r['wall_ms'] for b,r in zip(base,group)),
        paired_median_reduction_pct=stats.median(100*(1-r['wall_ms']/b['wall_ms']) for b,r in zip(base,group)),
        changed_transcripts=sum(words(r['text']) != words(b['text']) for b,r in zip(base,group)),
        worse_wer_runs=sum(r['word_errors'] > b['word_errors'] for b,r in zip(base,group)),
        better_wer_runs=sum(r['word_errors'] < b['word_errors'] for b,r in zip(base,group)),
        fallback_p=sum(r['fallback_p'] for r in group), fallback_h=sum(r['fallback_h'] for r in group),
        mean_stages_ms={k:stats.mean(r[k] for r in group) for k in ['mel','sample','encode','decode','batchd','prompt']},
    )

(out / 'runs.json').write_text(json.dumps(rows, ensure_ascii=False, indent=2) + '\n')
(out / 'summary.json').write_text(json.dumps(summary, indent=2) + '\n')
lines = ['| Setting | Mean processing | Reduction | Mean saved | Reference WER | Changed vs baseline | Worse / better WER runs |',
         '|---|---:|---:|---:|---:|---:|---:|']
for variant, s in summary.items():
    lines.append(f"| {variant} | {s['mean_ms']:.1f} ms | {s['reduction_pct']:.1f}% | {s['mean_saved_ms']:.1f} ms | {s['weighted_wer']*100:.1f}% | {s['changed_transcripts']}/32 | {s['worse_wer_runs']} / {s['better_wer_runs']} |")
lines += ['', '| Clip | Seconds | Baseline median | Text only | No fallback | Both |', '|---|---:|---:|---:|---:|---:|']
for clip, case in manifest.items():
    medians = [stats.median(r['wall_ms'] for r in rows if r['clip']==clip and r['variant']==v) for v in summary]
    lines.append(f"| {clip} | {case['seconds']:.1f} | " + ' | '.join(f'{m:.1f} ms' for m in medians) + ' |')
lines += ['', '| Setting | Mel | Sampling | Encoder | Decoder | Batched decoder | Prompt | Fallback p / h |', '|---|---:|---:|---:|---:|---:|---:|---:|']
for variant,s in summary.items():
    lines.append(f'| {variant} | ' + ' | '.join(f'{s["mean_stages_ms"][k]:.1f} ms' for k in ['mel','sample','encode','decode','batchd','prompt']) + f" | {s['fallback_p']} / {s['fallback_h']} |")
(out / 'tables.md').write_text('\n'.join(lines) + '\n')
print('\n'.join(lines))
