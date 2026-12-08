// Android services from MainActivity.kt: pickers, music playback, export.
// On other platforms (development, tests) pickers read paths from environment
// variables and playback/export are unavailable.

import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/services.dart';

class Picked {
  Picked(this.path, this.name);
  final String path;
  final String name;

  static Picked? from(Object? m) => m is Map ? Picked(m['path'] as String, m['name'] as String) : null;
}

class Album {
  Album(this.id, this.name, this.cover, this.count);
  final String id;
  final String name;
  final String cover;
  final int count;
}

class Song {
  Song(Map m)
    : uri = m['uri'] as String,
      name = m['name'] as String,
      title = m['title'] as String,
      artist = m['artist'] as String,
      durationMs = (m['duration'] as num).toInt(),
      added = (m['date'] as num).toInt();
  final String uri;
  final String name;
  final String title;
  final String artist;
  final int durationMs;

  /// Seconds since 1970.
  final int added;
}

class SubtitleFile {
  SubtitleFile(Map m)
    : uri = m['uri'] as String,
      name = m['name'] as String,
      folder = m['folder'] as String? ?? '',
      modified = (m['modified'] as num? ?? 0).toInt();
  final String uri;
  final String name;

  /// Subfolder inside the chosen folder ('' at its top).
  final String folder;

  /// Milliseconds since 1970.
  final int modified;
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

  static List<Picked> _fromEnv(String key) =>
      (Platform.environment[key] ?? '').split(':').where((p) => p.isNotEmpty).map((p) => Picked(p, p.split('/').last)).toList();

  static Future<List<Picked>> pickImages({bool multiple = true, String? albumName}) async {
    _init();
    if (!android) {
      final all = _fromEnv('MV_TEST_IMAGES');
      return multiple ? all : all.take(1).toList();
    }
    final list = await _channel.invokeMethod<List>('pickImages', {'multiple': multiple, 'albumName': albumName});
    return (list ?? []).map(Picked.from).whereType<Picked>().toList();
  }

  // ---- the app's own gallery and music list ----

  /// Asks for access to photos (`images`) or music (`audio`): `full`, `partial` or `denied`.
  static Future<String> mediaAccess(String kind) async {
    if (!android) return 'full';
    return await _channel.invokeMethod<String>('mediaAccess', {'kind': kind}) ?? 'denied';
  }

  static Future<void> openSettings() => _player('openSettings');

  static Future<List<Album>> albums() async {
    if (!android) {
      final all = _fromEnv('MV_TEST_IMAGES');
      if (all.isEmpty) return [];
      return [Album('', '모든 사진', all.first.path, all.length), Album('test', '테스트 앨범', all.last.path, all.length)];
    }
    final list = await _channel.invokeMethod<List>('albums') ?? [];
    return [for (final m in list.cast<Map>()) Album(m['id'] as String, m['name'] as String, m['cover'] as String, m['count'] as int)];
  }

  /// Photo URIs of an album, newest first.
  static Future<List<String>> photos(String album) async {
    if (!android) return [for (final p in _fromEnv('MV_TEST_IMAGES')) p.path];
    return (await _channel.invokeMethod<List>('photos', {'album': album}) ?? []).cast<String>();
  }

  static Future<Uint8List?> thumbnail(String uri, int size) async {
    if (!android) return File(uri).readAsBytes();
    return _channel.invokeMethod<Uint8List>('thumbnail', {'uri': uri, 'size': size});
  }

  /// Copies gallery photos into the app, in the given order.
  static Future<List<Picked>> importImages(List<String> uris) async {
    _init();
    if (!android) return [for (final u in uris) Picked(u, u.split('/').last)];
    final list = await _channel.invokeMethod<List>('importImages', {'uris': uris});
    return (list ?? []).map(Picked.from).whereType<Picked>().toList();
  }

  static Future<List<Song>> music() async {
    if (!android) {
      return [
        for (final p in _fromEnv('MV_TEST_AUDIO')) Song({'uri': p.path, 'name': p.name, 'title': p.name, 'artist': '', 'duration': 20000, 'date': 0}),
      ];
    }
    final list = await _channel.invokeMethod<List>('music') ?? [];
    return [for (final m in list.cast<Map>()) Song(m)];
  }

  static Future<Picked?> importFile(String uri) async {
    if (!android) return Picked(uri, uri.split('/').last);
    return Picked.from(await _channel.invokeMethod('importFile', {'uri': uri}));
  }

  static Future<void> previewPlay(String uri, [int ms = 0]) => _player('previewPlay', {'uri': uri, 'ms': ms});
  static Future<void> previewStop() => _player('previewStop');

  // ---- subtitle files ----

  /// Asks for a folder (Download/srt…) to list subtitles from; access is kept.
  static Future<String?> pickFolder() async {
    if (!android) return 'test';
    return _channel.invokeMethod<String>('pickFolder');
  }

  /// The folder's name and its .srt files (subfolders too), newest first.
  static Future<(String, List<SubtitleFile>)> subtitles(String tree) async {
    if (!android) {
      return (
        '테스트',
        [
          for (final p in _fromEnv('MV_TEST_TEXT')) SubtitleFile({'uri': p.path, 'name': p.name, 'folder': '', 'modified': 0}),
        ],
      );
    }
    final m = await _channel.invokeMethod<Map>('subtitles', {'tree': tree}) ?? {};
    return (m['name'] as String? ?? '', [for (final f in (m['files'] as List? ?? const []).cast<Map>()) SubtitleFile(f)]);
  }

  /// Saves subtitle text as Download/srt/[name]; returns where it went.
  static Future<String> saveSubtitle(String name, String text) async {
    if (!android) {
      final dir = Directory('${await filesDir()}/srt')..createSync(recursive: true);
      await File('${dir.path}/$name').writeAsString(text);
      return '${dir.path}/$name';
    }
    return await _channel.invokeMethod<String>('saveSubtitle', {'name': name, 'text': text}) ?? name;
  }

  // ---- app settings (settings.json in the app's files) ----

  static Future<File> _settingsFile() async => File('${await filesDir()}/settings.json');

  static Future<Map<String, dynamic>> settings() async {
    try {
      return jsonDecode(await (await _settingsFile()).readAsString()) as Map<String, dynamic>;
    } catch (_) {
      return {};
    }
  }

  static Future<void> saveSetting(String key, Object? value) async {
    final all = await settings();
    value == null ? all.remove(key) : all[key] = value;
    await (await _settingsFile()).writeAsString(jsonEncode(all));
  }

  /// [kind] is `audio`, `text` (subtitles) or `any`.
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
