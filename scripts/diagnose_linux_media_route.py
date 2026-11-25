#!/usr/bin/env python3
"""Compare IPv4 TCP and optional TLS handshakes to GoogleVideo with Iolit on and off."""
import argparse
import concurrent.futures
import errno
import json
import os
import signal
import socket
import ssl
import subprocess
import sys
import time

from diagnose_youtube_media import system_addresses, validate_url

CTL = '/opt/iolit/bin/iolitctl'


def control(command):
    result = subprocess.run([CTL, command, '--json'], text=True, capture_output=True, timeout=20)
    try:
        reply = json.loads(result.stdout)
    except ValueError:
        raise RuntimeError('Не удалось прочитать ответ iolitctl.') from None
    if result.returncode != 0 or not reply.get('ok'):
        raise RuntimeError(f'iolitctl {command}: {reply.get("error") or "команда не выполнена"}')
    return reply.get('data')


def status():
    snapshot = control('status')
    if snapshot.get('operation', {}).get('busy'):
        raise RuntimeError('Дождитесь завершения текущей операции Iolit.')
    service = dict(snapshot['service'])
    active = next((item for item in snapshot.get('strategies', [])
                   if item['id'] == service['strategy']), {})
    service['strategy_description'] = active.get('description')
    return service


def tcp_probe(target):
    host, address = target
    started = time.monotonic()
    result = {'host': host, 'address': address, 'port': 443}
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as connection:
            connection.settimeout(4)
            connection.connect((address, 443))
        result['tcp'] = 'connected'
    except TimeoutError:
        result['tcp'] = 'timeout'
    except OSError as error:
        result['tcp'] = {
            errno.ECONNREFUSED: 'refused', errno.ENETUNREACH: 'network_unreachable',
            errno.EHOSTUNREACH: 'host_unreachable', errno.EACCES: 'permission_denied',
            errno.EPERM: 'permission_denied',
        }.get(error.errno, 'error')
        result['errno'] = error.errno
    result['wall_time_ms'] = round((time.monotonic() - started) * 1000)
    return result


def tls_probe(target):
    host, address = target
    result = {'host': host, 'address': address, 'port': 443, 'tcp': 'not_connected', 'tls': 'not_attempted'}
    context = ssl.create_default_context()
    context.set_alpn_protocols(['h2', 'http/1.1'])
    started = time.monotonic()
    try:
        with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as connection:
            connection.settimeout(4)
            connection.connect((address, 443))
            result['tcp'] = 'connected'
            result['tcp_time_ms'] = round((time.monotonic() - started) * 1000)
            handshake_started = time.monotonic()
            with context.wrap_socket(connection, server_hostname=host) as secured:
                result['tls'] = 'connected'
                result['tls_time_ms'] = round((time.monotonic() - handshake_started) * 1000)
                result['tls_version'] = secured.version()
                result['alpn'] = secured.selected_alpn_protocol()
    except TimeoutError:
        result['tls' if result['tcp'] == 'connected' else 'tcp'] = 'timeout'
    except ssl.SSLCertVerificationError as error:
        result['tls'] = 'certificate_error'
        result['verify_code'] = error.verify_code
    except ssl.SSLError as error:
        result['tls'] = 'failed'
        result['ssl_reason'] = error.reason
    except OSError as error:
        result['tls' if result['tcp'] == 'connected' else 'tcp'] = 'error'
        result['errno'] = error.errno
    result['wall_time_ms'] = round((time.monotonic() - started) * 1000)
    return result


def measure(targets, running, tls=False):
    print(f'=== {"TCP + TLS" if tls else "Raw TCP"} / bypass={"on" if running else "off"} / uid={os.geteuid()} ===', flush=True)
    checks = [tcp_probe, tls_probe] if tls else [tcp_probe]
    jobs = [(check, target) for target in targets for check in checks]

    def run(job):
        check, target = job
        return check(target)

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as workers:
        reports = list(workers.map(run, jobs))
    for report in reports:
        print(json.dumps(report, ensure_ascii=False), flush=True)
    return reports


def compare(targets, tls=False):
    before = status()
    running = before['running']
    print(json.dumps({'initial_bypass_running': running, 'strategy': before['strategy'],
                      'strategy_description': before.get('strategy_description'),
                      'uid': os.geteuid()}, ensure_ascii=False), flush=True)
    if not running:
        raise RuntimeError('Сначала включите обход: sudo /opt/iolit/bin/iolitctl on')
    restore_needed = False

    def interrupted(_signum, _frame):
        raise KeyboardInterrupt

    previous_term = signal.signal(signal.SIGTERM, interrupted)
    try:
        on = measure(targets, True, tls=tls)
        # Mark restoration before sending: a lost reply may still mean off succeeded.
        restore_needed = True
        control('off')
        if status()['running']:
            raise RuntimeError('Служба не подтвердила выключение обхода.')
        off = measure(targets, False, tls=tls)
    finally:
        try:
            if restore_needed:
                previous_int = signal.signal(signal.SIGINT, signal.SIG_IGN)
                signal.signal(signal.SIGTERM, signal.SIG_IGN)
                try:
                    try:
                        control('on')
                        if not status()['running']:
                            raise RuntimeError('Service is not running')
                    except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError):
                        raise RuntimeError('Не удалось восстановить обход. Выполните sudo /opt/iolit/bin/iolitctl on') from None
                    print('Исходное состояние обхода восстановлено: включён.', flush=True)
                finally:
                    signal.signal(signal.SIGINT, previous_int)
        finally:
            signal.signal(signal.SIGTERM, previous_term)
    for enabled, disabled in zip(on, off):
        field = 'tls' if 'tls' in enabled else 'tcp'
        verdict = 'inconclusive'
        if enabled[field] == disabled[field] == 'connected':
            verdict = f'{field}_connects_in_both_modes'
        elif enabled[field] != 'connected' and disabled[field] == 'connected':
            verdict = f'{field}_fails_only_with_bypass'
        elif enabled[field] == 'connected' and disabled[field] != 'connected':
            verdict = f'{field}_connects_only_with_bypass'
        elif enabled[field] == disabled[field] == 'timeout':
            verdict = f'{field}_times_out_in_both_modes'
        print(json.dumps({'host': enabled['host'], 'address': enabled['address'],
                          'comparison': verdict}, ensure_ascii=False), flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('host', help='Media hostname from the browser, without a URL or query')
    parser.add_argument('--also', action='append', default=[], help='Another GoogleVideo hostname (up to two)')
    parser.add_argument('--compare-bypass', action='store_true', help='Requires service access via iolit group or root; briefly disable bypass, then restore it')
    parser.add_argument('--tls', action='store_true', help='Also check TLS with original SNI, certificate verification and ALPN')
    args = parser.parse_args()
    if len(args.also) > 2:
        raise RuntimeError('Можно добавить не более двух медиасерверов.')
    hosts = [validate_url(f'https://{host}/videoplayback?diagnostic=1')
             for host in [args.host, *args.also]]
    hosts.extend(['www.youtube.com', 'redirector.googlevideo.com'])
    targets = []
    for host in dict.fromkeys(hosts):
        print(f'=== DNS / {host} ===', flush=True)
        dns = system_addresses(host)
        targets.extend((host, address) for address in dns['addresses'][:2])
    if not targets:
        raise RuntimeError('Не удалось найти IPv4-адреса для проверки.')
    if args.compare_bypass:
        compare(targets, tls=args.tls)
    else:
        service = status()
        print(json.dumps({'strategy': service['strategy'],
                          'strategy_description': service.get('strategy_description')}, ensure_ascii=False), flush=True)
        measure(targets, service['running'], tls=args.tls)
    print('Проверены TCP' + (' и TLS' if args.tls else '') + '. Загрузка видео не проверялась.')


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, KeyError, RuntimeError, subprocess.SubprocessError) as error:
        message = str(error) if isinstance(error, (ValueError, RuntimeError)) else 'Не удалось выполнить диагностику.'
        print(message, file=sys.stderr)
        sys.exit(1)
    except KeyboardInterrupt:
        print('\nПроверка прервана.', file=sys.stderr)
        sys.exit(130)
