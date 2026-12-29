# Keep Rust JNI bridge methods and class intact under R8/ProGuard
-keep class com.proctor.exam.ProctorBridge { *; }
-keepclasseswithmembernames class com.proctor.exam.ProctorBridge {
    native <methods>;
}

# ML Kit face detection keep rules
-keep class com.google.mlkit.** { *; }
-dontwarn com.google.mlkit.**
