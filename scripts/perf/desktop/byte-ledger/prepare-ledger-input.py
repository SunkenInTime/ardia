import argparse
import json
import pathlib
import re
from urllib.parse import urlsplit, urlunsplit

parser = argparse.ArgumentParser()
parser.add_argument('output', type=pathlib.Path)
parser.add_argument('--primary', required=True, type=pathlib.Path)
parser.add_argument('--secondary', type=pathlib.Path)
args = parser.parse_args()
args.output.mkdir(parents=True, exist_ok=True, mode=0o700)

report_name = re.compile(r'(tail-)?(blank|site)-(\d+)\.json')
fields = ('startedAt', 'seconds', 'interface', 'host', 'build', 'benchmark',
          'total', 'processes', 'dnsPort53', 'viaEffectivePid', 'timeBuckets')
peer_aliases = {}
host_aliases = {}
target_aliases = {}

def replace_hashed_host(value):
    if not isinstance(value, str):
        return value
    url = urlsplit(value)
    if not url.hostname or not re.fullmatch(r'host-[0-9a-f]{16}\.invalid', url.hostname):
        return value
    alias = host_aliases.setdefault(url.hostname, f'legacy-host-{len(host_aliases)+1}.invalid')
    return urlunsplit((url.scheme, alias, url.path, '', ''))
captures = []

for host, source in [('Primary', args.primary), ('Secondary', args.secondary)]:
    if source is None:
        continue
    paths = []
    for file in source.glob('*.json'):
        match = report_name.fullmatch(file.name)
        if match:
            tail, scenario, run = match.groups()
            paths.append((bool(tail), int(run), scenario, file))
    if not paths:
        raise ValueError(f'No blank-N.json or site-N.json reports in {source}')
    for tail, run, scenario, path in sorted(paths):
        raw = json.loads(path.read_text())
        capture = {key: raw[key] for key in fields}
        url = raw['url']
        if (scenario == 'blank') != (url == 'about:blank'):
            raise ValueError(f'{path.name} does not match its scenario')
        if scenario == 'site' and (urlsplit(url).scheme != 'https' or not urlsplit(url).hostname):
            raise ValueError(f'{path.name} must record an HTTPS URL')
        capture['target'] = None if scenario == 'blank' else target_aliases.setdefault(url, len(target_aliases) + 1)
        capture['capture'] = {key: raw['capture'][key] for key in ('kernelDrops', 'tcpdumpVersion')}
        capture['httpResponseBytes'] = sum(group['received'] for group in raw['httpReceived'])
        capture['peers'] = []
        for peer in raw['peers']:
            address = peer['address']
            if address is not None and address not in peer_aliases:
                peer_aliases[address] = f'peer-{len(peer_aliases)+1}'
            capture['peers'].append({**peer, 'address': peer_aliases.get(address)})
        relative = pathlib.PurePosixPath('netlog', host.lower(), f'{path.stem}.netlog.json')
        destination = args.output / relative
        destination.parent.mkdir(parents=True, exist_ok=True)
        trace = source / 'portable-netlog' / relative.name
        portable = json.loads(trace.read_text())
        for event in portable['events']:
            params = event['params']
            for key in ('url', 'initiator'):
                if key in params:
                    params[key] = replace_hashed_host(params[key])
        destination.write_text(json.dumps(portable, separators=(',', ':')) + '\n')
        captures.append({
            'host': host, 'mode': 'tail' if tail else 'baseline', 'scenario': scenario, 'run': run,
            'netLog': str(relative), 'capture': capture,
        })

with (args.output / 'captures.jsonl').open('w', encoding='utf-8', newline='\n') as output:
    for row in captures:
        output.write(json.dumps(row, separators=(',', ':'), ensure_ascii=True) + '\n')
print(f'Prepared {len(captures)} captures with peer aliases')
