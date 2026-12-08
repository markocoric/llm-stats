# Release (R8) rules.

# kotlinx.serialization generates the serializer() factory methods reflectively.
-keepattributes *Annotation*, InnerClasses
-dontnote kotlinx.serialization.**

-keepclassmembers class com.llmstats.android.** {
    *** Companion;
}
-keepclasseswithmembers class com.llmstats.android.** {
    kotlinx.serialization.KSerializer serializer(...);
}
-keep,includedescriptorclasses class com.llmstats.android.**$$serializer { *; }

# OkHttp resolves some platform classes (Android vs JVM) reflectively.
-dontwarn okhttp3.internal.platform.**
-dontwarn org.conscrypt.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**

# Glance keeps widget receivers alive by class name from the manifest.
-keep class * extends androidx.glance.appwidget.GlanceAppWidgetReceiver { *; }
-keep class com.llmstats.android.widget.QuotaWidget { *; }

# TileService and the worker are instantiated by the framework.
-keep class com.llmstats.android.tile.QuotaTileService { *; }
-keep class com.llmstats.android.sync.SyncWorker { *; }
-keep class com.llmstats.android.notify.BadgeActionReceiver { *; }

# Keep the public API of the parity-critical domain layer: R8 inlining numeric
# rounding across these helpers would make the shared badge vectors meaningless.
-keepclassmembers class com.llmstats.android.domain.Format {
    public static *;
    static ** fixed(...);
    static ** roundHalfAwayFromZero(...);
}
