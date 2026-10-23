// The Rust engine (libmv_mobile.so) through dart:ffi. Commands and preview
// frames run on two background isolates so the UI never waits on them.

import 'dart:async';
import 'dart:convert';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:ffi/ffi.dart';

typedef _NewC = Pointer<Void> Function();
typedef _CallC = Pointer<Utf8> Function(Pointer<Void>, Pointer<Utf8>);
typedef _FreeStrC = Void Function(Pointer<Utf8>);
typedef _FreeStrD = void Function(Pointer<Utf8>);
typedef _RenderC = Int32 Function(Pointer<Void>, Uint64, Uint32, Uint32, Pointer<Uint8>);
typedef _RenderD = int Function(Pointer<Void>, int, int, int, Pointer<Uint8>);

DynamicLibrary _open() {
  if (Platform.isAndroid) return DynamicLibrary.open('libmv_mobile.so');
  // Desktop runs (tests, development) use the library built by cargo.
  final path = Platform.environment['MV_MOBILE_LIB'] ?? '../target/debug/libmv_mobile.so';
  return DynamicLibrary.open(path);
}

class _Lib {
  _Lib(DynamicLibrary lib)
    : create = lib.lookupFunction<_NewC, _NewC>('mv_engine_new'),
      call = lib.lookupFunction<_CallC, _CallC>('mv_call'),
      freeString = lib.lookupFunction<_FreeStrC, _FreeStrD>('mv_string_free'),
      render = lib.lookupFunction<_RenderC, _RenderD>('mv_render');

  final _NewC create;
  final _CallC call;
  final _FreeStrD freeString;
  final _RenderD render;
}

_Lib? _loaded;
_Lib get _lib => _loaded ??= _Lib(_open());

String _callSync(int engine, String cmd) {
  final c = cmd.toNativeUtf8();
  final r = _lib.call(Pointer.fromAddress(engine), c);
  malloc.free(c);
  final text = r.toDartString();
  _lib.freeString(r);
  return text;
}

/// A long-lived isolate answering requests in order.
class _Worker {
  _Worker._(this._send);

  final SendPort _send;
  final _waiting = <int, Completer<Object?>>{};
  int _next = 0;

  static Future<_Worker> start(int engine) async {
    final replies = ReceivePort();
    final first = Completer<SendPort>();
    late _Worker w;
    replies.listen((msg) {
      if (msg is SendPort) {
        first.complete(msg);
      } else if (msg is List) {
        w._waiting.remove(msg[0] as int)?.complete(msg[1]);
      }
    });
    await Isolate.spawn(_main, [replies.sendPort, engine]);
    w = _Worker._(await first.future);
    return w;
  }

  Future<Object?> request(List<Object?> msg) {
    final id = _next++;
    final c = Completer<Object?>();
    _waiting[id] = c;
    _send.send([id, ...msg]);
    return c.future;
  }

  static void _main(List<Object?> args) {
    final reply = args[0] as SendPort;
    final engine = args[1] as int;
    final inbox = ReceivePort();
    reply.send(inbox.sendPort);
    Pointer<Uint8> buf = nullptr;
    var bufLen = 0;
    inbox.listen((msg) {
      final m = msg as List;
      final id = m[0] as int;
      switch (m[1]) {
        case 'call':
          reply.send([id, _callSync(engine, m[2] as String)]);
        case 'render':
          final (t, w, h) = (m[2] as int, m[3] as int, m[4] as int);
          final len = w * h * 4;
          if (len > bufLen) {
            if (buf != nullptr) malloc.free(buf);
            buf = malloc<Uint8>(len);
            bufLen = len;
          }
          final ok = _lib.render(Pointer.fromAddress(engine), t, w, h, buf) == 0;
          reply.send([
            id,
            ok ? TransferableTypedData.fromList([buf.asTypedList(len)]) : null,
          ]);
      }
    });
  }
}

class EngineError implements Exception {
  EngineError(this.message);
  final String message;
  @override
  String toString() => message;
}

class Engine {
  Engine._(this.address, this._commands, this._frames);

  /// The native engine pointer, also handed to the Kotlin exporter.
  final int address;
  final _Worker _commands;
  final _Worker _frames;

  static Future<Engine> start() async {
    final address = _lib.create().address;
    return Engine._(address, await _Worker.start(address), await _Worker.start(address));
  }

  /// Runs a command; throws [EngineError] with the engine's message on failure.
  Future<Map<String, dynamic>> call(String op, [Map<String, Object?> args = const {}]) async {
    final text = await _commands.request([
      'call',
      jsonEncode({'op': op, ...args}),
    ]) as String;
    final reply = jsonDecode(text) as Map<String, dynamic>;
    if (reply['error'] != null) throw EngineError(reply['error'] as String);
    return reply;
  }

  /// The frame at [t] ms as a [w]×[h] image.
  Future<ui.Image?> frame(int t, int w, int h) async {
    final data = await _frames.request(['render', t, w, h]) as TransferableTypedData?;
    if (data == null) return null;
    final bytes = data.materialize().asUint8List();
    final done = Completer<ui.Image>();
    ui.decodeImageFromPixels(bytes, w, h, ui.PixelFormat.rgba8888, done.complete);
    return done.future;
  }
}

/// For tests: a stand-alone synchronous call.
Map<String, dynamic> callNow(int engine, String op, [Map<String, Object?> args = const {}]) =>
    jsonDecode(_callSync(engine, jsonEncode({'op': op, ...args}))) as Map<String, dynamic>;

Uint8List? renderNow(int engine, int t, int w, int h) {
  final buf = malloc<Uint8>(w * h * 4);
  try {
    if (_lib.render(Pointer.fromAddress(engine), t, w, h, buf) != 0) return null;
    return Uint8List.fromList(buf.asTypedList(w * h * 4));
  } finally {
    malloc.free(buf);
  }
}
