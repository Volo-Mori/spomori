import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 36
    namespace = "app.spomori.desktop"
    defaultConfig {
        manifestPlaceholders["usesCleartextTraffic"] = "true"
        applicationId = "app.spomori.desktop"
        minSdk = 26
        targetSdk = 35
        val rawVerName = tauriProperties.getProperty("tauri.android.versionName", "1.0.0")
        val verParts = rawVerName.split(".").mapNotNull { it.toIntOrNull() }
        val monotonicCode = if (verParts.size >= 3) {
            verParts[0] * 1_000_000 + verParts[1] * 10_000 + verParts[2] * 100
        } else {
            tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        }
        versionCode = monotonicCode
        versionName = rawVerName
    }
    signingConfigs {
        create("release") {
            val localKey = file("C:/Users/Ashwin Garg/.spomori-keys/spomori-release.jks")
            if (localKey.exists()) {
                storeFile = localKey
                storePassword = System.getenv("SPOMORI_KEY_PASS") ?: "spomori-release-local"
                keyAlias = "spomori"
                keyPassword = System.getenv("SPOMORI_KEY_PASS") ?: "spomori-release-local"
            }
        }
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            val localKey = file("C:/Users/Ashwin Garg/.spomori-keys/spomori-release.jks")
            if (localKey.exists()) {
                signingConfig = signingConfigs.getByName("release")
            }
            optimization {
               enable = true
            }
            proguardFiles(
                *fileTree(".") {
                  include("**/*.pro")
                  exclude("build/**")
                }.files.toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_1_8
        targetCompatibility = JavaVersion.VERSION_1_8
    }
    buildFeatures {
        buildConfig = true
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_1_8
    }
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("com.google.android.material:material:1.12.0")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.4")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.0")
}

apply(from = file("tauri.build.gradle.kts"))
