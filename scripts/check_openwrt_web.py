#!/usr/bin/env python3
"""Read-only HTTP/authentication check against the disposable router VM."""
import json
import re
import subprocess
import urllib.error
import urllib.request


def main():
    # Do not log the token, put it in a URL, or pass it as a process argument.
    token = subprocess.check_output([
        'ssh', '-p', '2222', '-o', 'ConnectTimeout=10', 'root@127.0.0.1',
        'test -f /etc/openwrt_release && '
        'test "$(cat /sys/class/net/eth1/address)" = 52:54:00:12:34:57 && '
        'cat /etc/iolit/web-token',
    ], text=True).strip()
    if not re.fullmatch(r'[0-9a-f]{64}', token):
        raise RuntimeError('Unexpected token format')
    base = 'http://127.0.0.1:8089'
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def request(body=None, key=None, origin=None):
        headers = {}
        if body is not None:
            headers['Content-Type'] = 'application/json'
        if key is not None:
            headers['Authorization'] = f'Bearer {key}'
        if origin is not None:
            headers['Origin'] = origin
        req = urllib.request.Request(base + ('/api' if body is not None else '/'),
                                     data=body, headers=headers)
        try:
            with opener.open(req, timeout=15) as response:
                return response.status, response.read(2 << 20), response.headers
        except urllib.error.HTTPError as error:
            return error.code, error.read(2 << 20), error.headers

    status, page, headers = request()
    assert status == 200 and b'<html' in page.lower(), 'Router page did not load'
    assert headers.get('Content-Security-Policy'), 'Missing CSP'
    print('Page and CSP: OK')
    snapshot = b'{"cmd":"snapshot"}'
    for label, key, origin, expected in [
        ('No token', None, base, 401),
        ('Wrong token', '0' * 64 if token != '0' * 64 else '1' * 64, base, 401),
        ('Foreign Origin', token, 'http://foreign.invalid', 403),
    ]:
        status, _, _ = request(snapshot, key, origin)
        assert status == expected, f'{label}: expected {expected}, got {status}'
        print(f'{label}: rejected ({status})')
    status, body, _ = request(snapshot, token, base)
    reply = json.loads(body)
    assert status == 200 and reply.get('ok'), 'Authenticated snapshot failed'
    assert reply['data']['service']['platform'] == 'linux', 'Unexpected platform'
    print('Authenticated API: OK; Iolit', reply['data']['version'])
    status, body, _ = request(b'{', token, base)
    assert status == 200 and json.loads(body).get('ok') is False, 'Invalid JSON accepted'
    status, body, _ = request(snapshot, token, base)
    assert status == 200 and json.loads(body).get('ok'), 'API failed after invalid request'
    print('Malformed request rejected; next request works: OK')
    print('OpenWrt web check passed. Token not printed; no state commands sent.')


if __name__ == '__main__':
    main()
