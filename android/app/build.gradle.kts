import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

// Version single source of truth lives in gradle.properties, mirroring the
// repo's Makefile approach (the server reads its version from Cargo.toml).
// Local names must differ from the DefaultConfig property names: inside
// `defaultConfig { }` an unqualified `versionName` resolves to the receiver's
// property (initially null), not this local. That shadowing silently produced
// VERSION_CODE = -1 and VERSION_NAME = "null" in the generated BuildConfig.
val appVersionName = providers.gradleProperty("VERSION_NAME").get()
// Optional: prefill the setup screen with a self-hosted server URL. Read from a
// gitignored `local.properties` (`llmStats.defaultServerUrl=...`) or a Gradle
// property (`-PllmStatsDefaultServerUrl=...`). Never put a token here;
// credentials are entered at runtime and live in the Android Keystore. Leave it
// empty to keep the setup screen blank, as for a public build.
val localProperties = Properties().apply {
    val file = rootProject.file("local.properties")
    if (file.exists()) file.inputStream().use { load(it) }
}
val defaultServerUrl = providers.gradleProperty("llmStatsDefaultServerUrl").orNull
    ?: localProperties.getProperty("llmStats.defaultServerUrl")
    ?: ""
val appVersionCode = providers.gradleProperty("VERSION_CODE").get().toInt()

android {
    namespace = "com.llmstats.android"
    // See gradle/libs.versions.toml: compileSdk 37 is available but removes the
    // Tile API this app uses and requires AGP 9, so the project stays on 36.
    compileSdk = 36

    defaultConfig {
        applicationId = "com.llmstats.android"
        // minSdk 26: notification channels, adaptive icons and Java 8 time
        // without desugaring. Nothing realistic in 2026 is excluded.
        minSdk = 26
        targetSdk = 36
        versionCode = appVersionCode
        versionName = appVersionName

        // The badge parity vectors live at the repository root so both the Swift
        // and the Kotlin suites read the same file. A missing file must fail the
        // build, never skip silently.
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        buildConfigField("String", "VERSION_NAME", "\"$appVersionName\"")
        buildConfigField("String", "DEFAULT_SERVER_URL", "\"$defaultServerUrl\"")
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        debug {
            // Debug builds may talk to a loopback dev server; release cannot.
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    testOptions {
        unitTests {
            isIncludeAndroidResources = true
        }
    }

    lint {
        abortOnError = true
        warningsAsErrors = false
        checkDependencies = false

        // The dependency versions in gradle/libs.versions.toml are pinned against
        // each artifact's AAR metadata, not against "latest": the newest Compose
        // and core releases require compileSdk 37 and AGP 9.1, and API 37 removes
        // the Tile members this app uses. "A newer version is available" is
        // therefore expected noise; the reasoning is written in the catalog.
        disable += "GradleDependency"
        disable += "NewerVersionAvailable"
        disable += "AndroidGradlePluginVersion"

        // targetSdk 36 is a tested choice (docs/android-app-plan.md §2), not an
        // oversight; raising it to 37 changes runtime behaviour for notifications
        // and must be validated on a device first.
        disable += "OldTargetApi"
    }

    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)

    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.ui.graphics)
    implementation(libs.compose.ui.tooling.preview)
    implementation(libs.compose.material3)
    implementation(libs.compose.material.icons.core)
    debugImplementation(libs.compose.ui.tooling)

    implementation(libs.androidx.work.runtime.ktx)
    implementation(libs.androidx.datastore.preferences)
    implementation(libs.androidx.security.crypto)

    implementation("androidx.glance:glance-appwidget:1.1.1")
    implementation("androidx.glance:glance-material3:1.1.1")

    implementation(libs.okhttp)
    implementation(libs.kotlinx.serialization.json)
    implementation(libs.kotlinx.coroutines.android)

    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.androidx.test.core)
    testImplementation(libs.mockwebserver)
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(platform(libs.compose.bom))
    testImplementation(libs.compose.ui.test.junit4)
    debugImplementation(libs.compose.ui.test.manifest)
}

tasks.withType<Test>().configureEach {
    // Repository root, resolved from this module's directory. Passed to the JVM
    // so the badge vector test reads the shared file instead of a copy.
    systemProperty(
        "llmstats.repoRoot",
        // This module lives in <repo>/android, so the shared vectors in
        // <repo>/tests are one level above the Gradle root project.
        rootProject.projectDir.parentFile.absolutePath,
    )
    testLogging {
        events("failed", "skipped")
        showStandardStreams = true
    }
}
