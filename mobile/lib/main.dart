import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

import 'engine.dart';
import 'home_page.dart';
import 'theme.dart';

Future<void> main() async {
  WidgetsFlutterBinding.ensureInitialized();
  SystemChrome.setPreferredOrientations([DeviceOrientation.portraitUp]);
  final engine = await Engine.start();
  runApp(MvApp(engine: engine));
}

class MvApp extends StatelessWidget {
  const MvApp({super.key, required this.engine});
  final Engine engine;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'MV Tool',
      debugShowCheckedModeBanner: false,
      theme: buildTheme(),
      home: HomePage(engine: engine),
    );
  }
}
