plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// One version for the desktop program and the app: the one in Cargo.toml.
val repo = rootDir.parentFile
val version = Regex("""(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"""").find(repo.resolve("Cargo.toml").readText())!!
val (major, minor, patch) = version.destructured

// The owner's key, when the environment hands one over. Without it every
// build is signed with the debug key kept beside this project.
val keystore = System.getenv("ANDROID_KEYSTORE_FILE")

// Phones are arm64. `-Phuepick.abis=x86_64` makes a release that an emulator runs.
val releaseAbis = (findProperty("huepick.abis") as String?)?.split(",") ?: listOf("arm64-v8a")

android {
    namespace = "io.github.x68656c6c.huepick"
    compileSdk = 36
    // the one the Nix shell carries; its SDK cannot be added to
    buildToolsVersion = "36.0.0"

    defaultConfig {
        applicationId = "io.github.x68656c6c.huepick"
        minSdk = 29
        targetSdk = 36
        versionCode = major.toInt() * 10000 + minor.toInt() * 100 + patch.toInt()
        versionName = "$major.$minor.$patch"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    signingConfigs {
        // Not a secret: it is in the repository so that every build, on any
        // machine, installs over the last. It says nothing about who built it.
        getByName("debug") {
            storeFile = rootProject.file("debug.keystore")
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        debug {
            // the emulator is x86_64, a phone arm64
            ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        }
        release {
            ndk { abiFilters += releaseAbis }
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            signingConfig = signingConfigs.getByName(if (keystore != null) "release" else "debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    sourceSets["main"].jniLibs.srcDir(layout.buildDirectory.dir("rust"))
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

// The Rust half: android/bridge and the core it wraps, built for both
// processors into where the packaging looks for native libraries.
val rust = tasks.register<Exec>("rust") {
    workingDir = repo
    // symbols are of no use on a phone and triple the library
    environment("CARGO_PROFILE_RELEASE_STRIP", "symbols")
    commandLine(
        "cargo", "ndk", "-t", "arm64-v8a", "-t", "x86_64", "--platform", "29",
        "-o", layout.buildDirectory.dir("rust").get().asFile.path,
        "build", "--release", "--locked", "-p", "huepick-android",
    )
    inputs.dir(repo.resolve("core/src"))
    inputs.dir(repo.resolve("core/assets"))
    inputs.dir(repo.resolve("android/bridge/src"))
    inputs.files(repo.resolve("Cargo.lock"), repo.resolve("core/Cargo.toml"), repo.resolve("android/bridge/Cargo.toml"))
    outputs.dir(layout.buildDirectory.dir("rust"))
}
tasks.named("preBuild") { dependsOn(rust) }

dependencies {
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test:core:1.7.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
}
