#!/usr/bin/env python3
"""Compare a fresh browser videoplayback URL over TCP and QUIC; print no URL tokens."""
import argparse
import getpass
import ipaddress
import json
import queue
import shutil
import socket
import subprocess
import sys
import threading
import time
from urllib.parse import parse_qs, urlsplit


def validate_url(value):
    if len(value) > 32768 or any(ord(c) <= 32 or ord(c) == 127 for c in value):
        raise ValueError('Некорректный URL запроса.')
    try:
        url = urlsplit(value)
        valid = (url.scheme == 'https' and url.hostname is not None
                 and url.hostname.endswith('.googlevideo.com')
                 and url.port in (None, 443) and not url.username
                 and not url.password and not url.fragment
                 and url.path == '/videoplayback' and bool(url.query))
    except ValueError:
        valid = False
    if not valid:
        raise ValueError('Нужен HTTPS URL запроса /videoplayback на сервере *.googlevideo.com.')
    expiry = parse_qs(url.query).get('expire', [''])[0]
    if expiry.isdecimal() and int(expiry) <= time.time():
        raise ValueError('Срок URL истёк. Скопируйте свежий запрос из браузера.')
    return url.hostname


def system_addresses(host):
    result = queue.Queue()

    def lookup():
        try:
            addresses = socket.getaddrinfo(host, 443, socket.AF_INET, socket.SOCK_STREAM)
            result.put({'status': 'ok', 'addresses': list(dict.fromkeys(a[4][0] for a in addresses))})
        except OSError:
            result.put({'status': 'failed', 'addresses': []})

    # A stalled system resolver must not hold up the rest of the diagnostic.
    threading.Thread(target=lookup, daemon=True).start()
    try:
        report = result.get(timeout=4)
    except queue.Empty:
        report = {'status': 'timeout', 'addresses': []}
    print(json.dumps({'system_dns': report}, ensure_ascii=False), flush=True)
    return report


def doh_addresses(host):
    addresses = []
    for resolver in ('https://1.1.1.1/dns-query', 'https://8.8.8.8/resolve'):
        result = subprocess.run([
            'curl', '-q', '--noproxy', '*', '--proto', '=https', '-4',
            '--connect-timeout', '3', '--max-time', '5', '--silent', '--show-error', '--fail',
            '--get', '--data-urlencode', f'name={host}', '--data-urlencode', 'type=A',
            '--header', 'accept: application/dns-json', resolver,
        ], capture_output=True, text=True, timeout=8)
        found = []
        if result.returncode == 0:
            try:
                answer = json.loads(result.stdout)
                if answer.get('Status') == 0:
                    for record in answer.get('Answer', []):
                        if record.get('type') == 1:
                            address = ipaddress.ip_address(record.get('data', ''))
                            if address.version == 4 and address.is_global:
                                found.append(str(address))
            except (ValueError, TypeError, AttributeError):
                pass
        print(json.dumps({'dns_over_https': resolver, 'curl_exit': result.returncode,
                          'addresses': found}, ensure_ascii=False), flush=True)
        addresses.extend(found)
    return list(dict.fromkeys(addresses))


def failure_stage(code, metrics, error):
    error = error.lower()
    if code == 0:
        return 'completed'
    if code == 6 or 'resolv' in error or 'dns' in error:
        return 'dns'
    if metrics.get('time_appconnect', 0):
        return 'http_or_body'
    if metrics.get('time_connect', 0) or 'ssl' in error or 'tls' in error or 'quic' in error:
        return 'tls_or_quic'
    if code == 7 or 'connect' in error:
        # curl's connect deadline includes TCP, TLS and QUIC handshakes.
        # Generic connection errors and missing timing fields do not isolate TCP.
        return 'connection_phase'
    return 'unknown'


def probe(value, label, flags, address=None):
    # URL is passed through stdin, so its signature stays out of the process list.
    config = 'url = "' + value.replace('\\', '\\\\').replace('"', '\\"') + '"\n'
    command = ['curl', '-q', '--config', '-', '--noproxy', '*', '--proto', '=https',
               '--proto-redir', '=https', '--location', '--max-redirs', '2', '-4',
               '--connect-timeout', '4', '--max-time', '12', '--range', '0-262143',
               '--max-filesize', '2097152', '--silent', '--show-error',
               '--output', '/dev/null', '--write-out', '%{json}', *flags]
    if address:
        command.extend(['--resolve', f'{urlsplit(value).hostname}:443:{address}'])
    started = time.monotonic()
    result = subprocess.run(command, input=config, text=True, capture_output=True, timeout=16)
    try:
        metrics = json.loads(result.stdout)
    except json.JSONDecodeError:
        metrics = {}
    fields = ['http_code', 'http_version', 'remote_ip', 'time_namelookup', 'time_connect', 'time_appconnect',
              'time_starttransfer', 'time_total', 'size_download', 'speed_download']
    report = {key: metrics.get(key) for key in fields}
    report['test'] = label
    report['curl_exit'] = result.returncode
    report['wall_time_ms'] = round((time.monotonic() - started) * 1000)
    diagnostic_error = (str(metrics.get('errormsg', '')) + result.stderr).replace(value, '[URL]')
    report['stage'] = failure_stage(result.returncode, metrics, diagnostic_error)
    if result.returncode == 63:
        report['note'] = 'Ответ превышает лимит 2 MiB. Загрузка остановлена; результат неполный.'
    elif metrics.get('http_code') in (401, 403, 410):
        report['note'] = 'Сервер отклонил URL. Это не подтверждает блокировку DPI; скопируйте свежий запрос.'
    if result.returncode:
        # Raw stderr and curl's errormsg/url fields may contain signed parameters.
        report['error'] = {
            6: 'Не удалось найти адрес медиасервера.',
            7: 'Не удалось подключиться к медиасерверу.',
            28: 'Истекло время ожидания.',
            35: 'Ошибка TLS или QUIC при установлении соединения.',
            60: 'Не удалось проверить сертификат сервера.',
            92: 'Ошибка потока HTTP/2.',
            95: 'Ошибка потока HTTP/3.',
        }.get(result.returncode, f'curl завершился с кодом {result.returncode}.')
    print(json.dumps(report, ensure_ascii=False, indent=2), flush=True)
    return report


def received_media(report):
    return (report['curl_exit'] == 0 and report.get('http_code') in (200, 206)
            and (report.get('size_download') or 0) > 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    if not shutil.which('curl'):
        raise ValueError('Установите curl.')
    print('Оставьте обход включённым. В браузере: F12 → Сеть → videoplayback → Копировать URL.', flush=True)
    value = (getpass.getpass('URL (ввод скрыт): ') if sys.stdin.isatty()
             else sys.stdin.read(32770)).strip()
    host = validate_url(value)
    print(f'Диагностика v2. Медиасервер: {host}', flush=True)
    system_addresses(host)
    version = subprocess.run(['curl', '-q', '--version'], text=True, capture_output=True, check=True).stdout
    features = next((line.split()[1:] for line in version.splitlines() if line.startswith('Features:')), [])
    protocols = [('HTTP 1.1 / TCP', ['--http1.1'])]
    if 'HTTP2' in features:
        protocols.append(('HTTP 2 / TCP', ['--http2']))
    if 'HTTP3' in features:
        protocols.append(('HTTP 3 / QUIC', ['--http3-only']))
    first = probe(value, 'IPv4 / системный DNS / ' + protocols[0][0], protocols[0][1])
    reports = [first]
    # Repeating the same DNS timeout for every transport gives no new evidence.
    if first.get('remote_ip') or first['curl_exit'] == 0:
        reports.extend(probe(value, 'IPv4 / системный DNS / ' + label, flags)
                       for label, flags in protocols[1:])
    if not any(received_media(report) for report in reports):
        print('Сравнение с адресами из публичного защищённого DNS; TLS проверяет исходное имя.', flush=True)
        addresses = doh_addresses(host)
        for address in addresses[:2]:
            resolved = [probe(value, f'IPv4 / фиксированный IP {address} / ' + label, flags, address)
                        for label, flags in protocols]
            if any(received_media(report) for report in resolved):
                print('С фиксированным IP получены данные видеопотока. Сравните системный DNS и выбор адреса.', flush=True)
                break
    print('Проверен частичный запрос видеопотока. Это не проверка всего ролика или звука.')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, subprocess.SubprocessError) as error:
        # Avoid rendering exceptions that might embed the signed URL.
        message = str(error) if isinstance(error, ValueError) else 'Не удалось выполнить проверку curl.'
        print(message, file=sys.stderr)
        sys.exit(1)
    except (KeyboardInterrupt, EOFError):
        print('\nПроверка отменена.', file=sys.stderr)
        sys.exit(130)
