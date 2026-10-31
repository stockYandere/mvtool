// Subtitle fonts: the engine's built-in Nanum Gothic, fonts shipped with the
// app, the phone's own Korean fonts and font files the user added. The engine
// reads fonts from files, so shipped ones are copied to app storage once.

import 'dart:io';

import 'package:flutter/services.dart';

import 'engine.dart';
import 'platform.dart';

class FontChoice {
  FontChoice(this.name, this.path, {this.note = '', this.userAdded = false});

  final String name;

  /// Font file for the engine; null is the built-in Nanum Gothic.
  final String? path;
  final String note;
  final bool userAdded;

  /// Family name the font is registered under for previews in the app.
  String? family;
}

const _shipped = [('Jua-Regular.ttf', '주아체', '둥근 글씨'), ('NanumMyeongjo-ExtraBold.ttf', '나눔명조', '굵은 명조')];

class Fonts {
  static final _loaded = <String, String>{};

  static Future<Directory> _dir(String sub) async => Directory('${await Native.filesDir()}/fonts/$sub')..createSync(recursive: true);

  /// The built-in, shipped and user-added fonts (quick to list).
  static Future<List<FontChoice>> local(Engine engine) async {
    final out = <FontChoice>[FontChoice('나눔고딕', null, note: '기본')];
    final shipped = await _dir('app');
    for (final (file, name, note) in _shipped) {
      final f = File('${shipped.path}/$file');
      if (!f.existsSync()) {
        final data = await rootBundle.load('assets/fonts/$file');
        await f.writeAsBytes(data.buffer.asUint8List(), flush: true);
      }
      out.add(FontChoice(name, f.path, note: note));
    }
    for (final f in (await _dir('user')).listSync().whereType<File>()) {
      final name = (await engine.call('font_name', {'path': f.path}))['result'] as String?;
      if (name != null) out.add(FontChoice(name, f.path, note: '추가한 글꼴', userAdded: true));
    }
    return out;
  }

  /// The phone's own Korean fonts (the first call reads the font files, so it takes a moment).
  static Future<List<FontChoice>> system(Engine engine) async {
    try {
      final list = ((await engine.call('system_fonts'))['result'] as List).cast<Map>();
      return [for (final m in list) FontChoice(m['name'] as String, m['path'] as String, note: '휴대폰 글꼴')];
    } on EngineError {
      return const [];
    }
  }

  /// Makes [f] usable as a Flutter font for its preview; returns its family.
  static Future<String?> preview(FontChoice f) async {
    final path = f.path;
    if (path == null) return null;
    final known = _loaded[path];
    if (known != null) return f.family = known;
    try {
      final family = 'mvfont${_loaded.length}';
      final bytes = await File(path).readAsBytes();
      await (FontLoader(family)..addFont(Future.value(ByteData.sublistView(bytes)))).load();
      _loaded[path] = family;
      return f.family = family;
    } catch (_) {
      return null;
    }
  }

  /// Adds a font file the user picked; returns its name, or null when it isn't
  /// a font with Korean letters.
  static Future<String?> add(Engine engine, Picked picked) async {
    final name = (await engine.call('font_name', {'path': picked.path}))['result'] as String?;
    if (name == null) return null;
    final dir = await _dir('user');
    final ext = picked.name.contains('.') ? picked.name.substring(picked.name.lastIndexOf('.')) : '.ttf';
    await File(picked.path).copy('${dir.path}/${DateTime.now().millisecondsSinceEpoch}$ext');
    return name;
  }

  static Future<void> remove(FontChoice f) async {
    if (f.userAdded && f.path != null) await File(f.path!).delete();
  }
}
