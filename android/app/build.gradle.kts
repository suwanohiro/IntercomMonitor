plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "jp.intercommonitor.camera"
    compileSdk = 35
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    defaultConfig {
        applicationId = "jp.intercommonitor.camera"
        minSdk = 28
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }
    val storePath = System.getenv("INTERCOM_KEYSTORE")
    if (!storePath.isNullOrBlank()) {
        signingConfigs {
            create("releaseKey") {
                storeFile = file(storePath)
                storePassword = System.getenv("INTERCOM_STORE_PASSWORD")
                keyAlias = System.getenv("INTERCOM_KEY_ALIAS")
                keyPassword = System.getenv("INTERCOM_KEY_PASSWORD")
            }
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("releaseKey")
    }
}

dependencies {
    implementation("androidx.core:core:1.15.0")
    testImplementation("junit:junit:4.13.2")
}
