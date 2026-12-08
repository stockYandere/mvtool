// Photo selection is delegated to the phone's Gallery app.
import 'dart:async';

import 'package:flutter/material.dart';

import '../platform.dart';
import '../theme.dart';

/// Opens the native gallery and copies selected photos into project storage.
Future<List<Picked>> pickPhotos(BuildContext context, {bool multiple = true, String title = '사진 선택'}) async {
  if (!Native.android) return Native.pickImages(multiple: multiple);
  // Album lookup needs media access. Denial still allows the native picker.
  await Native.mediaAccess('images');
  if (!context.mounted) return const [];
  final navigator = Navigator.of(context, rootNavigator: true);
  final route = DialogRoute<void>(
    context: context,
    barrierDismissible: false,
    builder: (_) => PopScope(
      canPop: false,
      child: AlertDialog(
        title: Text(title),
        content: StreamBuilder<(int, int)>(
          stream: Native.importProgress,
          builder: (_, snapshot) {
            final progress = snapshot.data;
            return Text(progress == null
                ? '갤러리에서 사진을 선택해 주세요'
                : '사진 가져오는 중 · ${progress.$1}/${progress.$2}');
          },
        ),
      ),
    ),
  );
  unawaited(navigator.push(route));
  try {
    return await Native.pickImages(multiple: multiple, albumName: 'NAI Pocket');
  } catch (e) {
    if (context.mounted) toast(context, '사진을 가져오지 못했습니다: $e');
    return const [];
  } finally {
    if (route.isActive) navigator.removeRoute(route);
  }
}
