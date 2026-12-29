# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

# Keep Omnimea Tauri Android plugins, commands, callbacks, and argument classes from R8 stripping.
-keep @app.tauri.annotation.TauriPlugin class ** { *; }
-keep @app.tauri.annotation.InvokeArg class ** { *; }
-keepclassmembers class ** {
    @app.tauri.annotation.Command <methods>;
    @app.tauri.annotation.ActivityCallback <methods>;
}
-keep class app.omnimea.QuickUnlockPlugin { *; }
-keep class app.omnimea.DocumentPlugin { *; }
-keep class app.omnimea.BackgroundPlugin { *; }
-keep class app.omnimea.ConnectionService { *; }
-keep class app.omnimea.*Args { *; }
