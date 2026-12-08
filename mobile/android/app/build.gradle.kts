plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "io.github.stockyandere.mvtool"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "io.github.stockyandere.mvtool"
        // Android 10+: MediaStore saving without storage permission.
        minSdk = 29
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
        // The Rust engine is built for 64-bit ARM only (every phone since ~2017).
        ndk { abiFilters += listOf("arm64-v8a") }
    }

    // A fixed key so a newer APK installs over the old one and keeps the projects.
    // (For a store release, replace it with a secret key.)
    signingConfigs {
        create("sideload") {
            storeFile = file("mvtool-sideload.jks")
            storePassword = "mvtool-sideload"
            keyAlias = "mvtool"
            keyPassword = "mvtool-sideload"
        }
    }

    buildTypes {
        release {
            signingConfig = signingConfigs.getByName("sideload")
        }
        debug {
            signingConfig = signingConfigs.getByName("sideload")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

// Builds the Rust engine (crates/mv-mobile) into jniLibs before every build.
// Needs cargo-ndk (`cargo install cargo-ndk`) and the NDK from the Android SDK.
val buildRust by tasks.registering(Exec::class) {
    val release = gradle.startParameter.taskNames.any { it.contains("Release", ignoreCase = true) }
    workingDir = rootProject.file("../..")
    commandLine(
        listOf("cargo", "ndk", "-t", "arm64-v8a", "-P", "29", "-o", "mobile/android/app/src/main/jniLibs", "build", "-p", "mv-mobile") +
            (if (release) listOf("--release") else emptyList()),
    )
}
tasks.named("preBuild") { dependsOn(buildRust) }

dependencies {
    testImplementation("junit:junit:4.13.2")
}
