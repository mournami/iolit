"""State restoration is required even when a service reply or a probe is lost."""
import contextlib
import io
from pathlib import Path
import sys
import unittest
from unittest.mock import MagicMock, patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import diagnose_linux_media_route as route


class RestorationTests(unittest.TestCase):
    def exercise(self, probe_error=None, off_error=None, on_error=None, initial=True):
        events = []
        running = initial

        def status():
            return {'running': running, 'strategy': 'general-alt'}

        def control(command):
            nonlocal running
            events.append(command)
            if command == 'off':
                running = False
                if off_error:
                    raise off_error
            elif command == 'on':
                if on_error:
                    raise on_error
                running = True
            else:
                raise AssertionError('Unexpected mutation: ' + command)

        def measure(_targets, enabled, **_options):
            events.append('measure_on' if enabled else 'measure_off')
            if not enabled and probe_error:
                raise probe_error
            return [{'host': 'test.googlevideo.com', 'address': '192.0.2.1', 'tcp': 'timeout'}]

        with patch.object(route, 'status', side_effect=status), \
             patch.object(route, 'control', side_effect=control), \
             patch.object(route, 'measure', side_effect=measure), \
             patch.object(route.signal, 'signal', return_value=route.signal.SIG_DFL), \
             contextlib.redirect_stdout(io.StringIO()) as output:
            error = None
            try:
                route.compare([('test.googlevideo.com', '192.0.2.1')])
            except BaseException as caught:
                error = caught
        return running, events, error, output.getvalue()

    def test_success_restores_enabled_state_and_compares_same_targets(self):
        running, events, error, output = self.exercise()
        self.assertTrue(running)
        self.assertIsNone(error)
        self.assertEqual(events, ['measure_on', 'off', 'measure_off', 'on'])
        self.assertIn('tcp_times_out_in_both_modes', output)

    def test_ctrl_c_while_disabled_restores_enabled_state(self):
        running, events, error, _ = self.exercise(probe_error=KeyboardInterrupt())
        self.assertTrue(running)
        self.assertIsInstance(error, KeyboardInterrupt)
        self.assertEqual(events[-1], 'on')

    def test_failed_probe_while_disabled_restores_enabled_state(self):
        running, _, error, _ = self.exercise(probe_error=OSError('probe failed'))
        self.assertTrue(running)
        self.assertIsInstance(error, OSError)

    def test_lost_disable_reply_still_restores_enabled_state(self):
        running, events, error, _ = self.exercise(off_error=RuntimeError('reply lost'))
        self.assertTrue(running)
        self.assertIsInstance(error, RuntimeError)
        self.assertEqual(events, ['measure_on', 'off', 'on'])

    def test_failed_restore_reports_manual_recovery_command(self):
        running, _, error, _ = self.exercise(on_error=RuntimeError('service unavailable'))
        self.assertFalse(running)
        self.assertIn('sudo /opt/iolit/bin/iolitctl on', str(error))

    def test_initially_disabled_bypass_is_not_changed(self):
        running, events, error, _ = self.exercise(initial=False)
        self.assertFalse(running)
        self.assertEqual(events, [])
        self.assertIsInstance(error, RuntimeError)


class TlsTests(unittest.TestCase):
    def probe(self, connect_error=None, handshake_error=None):
        connection = MagicMock()
        connection.connect.side_effect = connect_error
        context = MagicMock()
        context.wrap_socket.side_effect = handshake_error
        secured = context.wrap_socket.return_value.__enter__.return_value
        secured.version.return_value = 'TLSv1.3'
        secured.selected_alpn_protocol.return_value = 'h2'
        with patch.object(route.socket, 'socket') as socket, \
             patch.object(route.ssl, 'create_default_context', return_value=context):
            socket.return_value.__enter__.return_value = connection
            result = route.tls_probe(('node.googlevideo.com', '192.0.2.1'))
        return result, connection, context

    def test_tls_uses_original_hostname_with_certificate_verification(self):
        result, connection, context = self.probe()
        connection.connect.assert_called_once_with(('192.0.2.1', 443))
        context.wrap_socket.assert_called_once_with(connection, server_hostname='node.googlevideo.com')
        context.set_alpn_protocols.assert_called_once_with(['h2', 'http/1.1'])
        self.assertEqual((result['tcp'], result['tls']), ('connected', 'connected'))
        self.assertEqual((result['tls_version'], result['alpn']), ('TLSv1.3', 'h2'))

    def test_tcp_timeout_does_not_report_a_tls_timeout(self):
        result, _, context = self.probe(connect_error=TimeoutError())
        self.assertEqual((result['tcp'], result['tls']), ('timeout', 'not_attempted'))
        context.wrap_socket.assert_not_called()

    def test_tls_timeout_preserves_successful_tcp_result(self):
        result, _, _ = self.probe(handshake_error=TimeoutError())
        self.assertEqual((result['tcp'], result['tls']), ('connected', 'timeout'))

    def test_generic_curl_connect_deadline_does_not_identify_raw_tcp(self):
        import diagnose_youtube_media as media
        self.assertEqual(media.failure_stage(28, {}, 'Connection timed out'), 'connection_phase')
        self.assertEqual(media.failure_stage(28, {}, 'Resolving timed out'), 'dns')


if __name__ == '__main__':
    unittest.main()
