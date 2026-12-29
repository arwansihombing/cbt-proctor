plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.proctor.exam"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.proctor.exam"
        minSdk = 24
        targetSdk = 35
        versionCode = 2
        versionName = "2.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a", "armeabi-v7a")
        }
    }

    sourceSets {
        getByName("main") {
            // Output directory of `cargo-ndk -o android/app/src/main/jniLibs build --release`
            jniLibs.srcDirs("src/main/jniLibs")
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
        debug {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }

    androidResources {
        // Required so TensorFlow Lite can mmap the bundled MobileFaceNet model without decompression
        noCompress += "tflite"
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.15.0")
    implementation("androidx.appcompat:appcompat:1.7.0")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.8.7")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.9.0")

    // Lightweight CameraX (YUV ImageAnalysis only, no PreviewView)
    val cameraxVersion = "1.4.0"
    implementation("androidx.camera:camera-core:$cameraxVersion")
    implementation("androidx.camera:camera-camera2:$cameraxVersion")
    implementation("androidx.camera:camera-lifecycle:$cameraxVersion")

    // Fast on-device ML Kit Face Detection (no cloud upload, minimal model)
    implementation("com.google.mlkit:face-detection:16.1.7")

    // Decision D1: Bundled MobileFaceNet TFLite runtime (~5 MB model in assets/models/)
    implementation("org.tensorflow:tensorflow-lite:2.16.1")

    // Unit tests for pure Kotlin helpers (deep link, scramble, float32 codec)
    testImplementation("junit:junit:4.13.2")
}
