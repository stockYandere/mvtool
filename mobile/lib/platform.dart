// Android services from MainActivity.kt: pickers, music playback, export.
// On other platforms (development, tests) pickers read paths from environment
// variables and playback/export are unavailable.

import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';

class Picked {
  Picked(this.path, this.name);
  final String path;
  final String name;

  static Picked? from(Object? m) => m is Map ? Picked(m['path'] as String, m['name'] as String) : null;
}

class Native {
  static const _channel = MethodChannel('mvtool/platform');
  static final _progress = StreamController<double>.broadcast();
  static final _imports = StreamController<(int, int)>.broadcast();
  static bool _ready = false;

  static bool get android => Platform.isAndroid;

  static void _init() {
    if (_ready) return;
    _ready = true;
    _channel.setMethodCallHandler((call) async {
      switch (call.method) {
        case 'exportProgress':
          _progress.add((call.arguments as num).toDouble());
        case 'importProgress':
          final m = call.arguments as Map;
          _imports.add((m['done'] as int, m['total'] as int));
      }
      return null;
    });
  }

  /// Export progress, 0 – 1.
  static Stream<double> get exportProgress {
    _init();
    return _progress.stream;
  }

  /// Photos imported so far, and how many were picked.
  static Stream<(int, int)> get importProgress {
    _init();
    return _imports.stream;
  }

  static Future<String> filesDir() async {
    if (!android) {
      final dir = Directory(Platform.environment['MV_FILES_DIR'] ?? '${Directory.systemTemp.path}/mvtool-files');
      dir.createSync(recursive: true);
      return dir.path;
    }
    return await _channel.invokeMethod<String>('filesDir') ?? '';
  }

  static List<Picked> _fromEnv(String key) => (Platform.environment[key] ?? '')
      .split(':')
      .where((p) => p.isNotEmpty)
      .map((p) => Picked(p, p.split('/').last))
      .toList();

  static Future<List<Picked>> pickImages({bool multiple = true}) async {
    _init();
    if (!android) {
      final all = _fromEnv('MV_TEST_IMAGES');
      return multiple ? all : all.take(1).toList();
    }
    final list = await _channel.invokeMethod<List>('pickImages', {'multiple': multiple});
    return (list ?? []).map(Picked.from).whereType<Picked>().toList();
  }

  /// [kind] is `audio` or `text`.
  static Future<Picked?> pickFile(String kind) async {
    if (!android) {
      final all = _fromEnv(kind == 'audio' ? 'MV_TEST_AUDIO' : 'MV_TEST_TEXT');
      return all.isEmpty ? null : all.first;
    }
    return Picked.from(await _channel.invokeMethod('pickFile', {'kind': kind}));
  }

  static Future<void> _player(String method, [Map<String, Object?>? args]) async {
    if (!android) return;
    await _channel.invokeMethod(method, args);
  }

  static Future<void> playerLoad(String path) => _player('playerLoad', {'path': path});
  static Future<void> playerPlay(int ms, double volume) => _player('playerPlay', {'ms': ms, 'volume': volume});
  static Future<void> playerPause() => _player('playerPause');
  static Future<void> playerVolume(double volume) => _player('playerVolume', {'volume': volume});
  static Future<void> playerRelease() => _player('playerRelease');

  /// Position of the playing music in ms, or -1 when it isn't playing.
  static Future<int> playerPosition() async {
    if (!android) return -1;
    return await _channel.invokeMethod<int>('playerPosition') ?? -1;
  }

  /// Exports the engine's project and returns the saved video's URI (null if cancelled).
  static Future<String?> export({required int engine, required int width, required int height, required int fps, required int bitrate}) async {
    _init();
    if (!android) throw PlatformException(code: 'unsupported', message: '내보내기는 Android에서만 됩니다');
    return _channel.invokeMethod<String>('export', {'engine': engine, 'width': width, 'height': height, 'fps': fps, 'bitrate': bitrate});
  }

  static Future<void> cancelExport() => _player('cancelExport');
  static Future<void> openVideo(String uri) => _player('openVideo', {'uri': uri});
  static Future<void> shareVideo(String uri) => _player('shareVideo', {'uri': uri});
  static Future<void> keepScreenOn(bool on) => _player('keepScreenOn', {'on': on});
}
