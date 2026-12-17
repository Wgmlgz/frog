import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
    id("com.chaquo.python") version "17.1.0"
}

android {
    namespace = "com.wgmlgz.frog.tvpython"
    compileSdk = 36

    defaultConfig {
        minSdk = 24
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }
}

abstract class BuildPixelHelper : Exec() {
    @get:OutputDirectory
    abstract val assets: DirectoryProperty
}

val pixelBridge = layout.projectDirectory.dir("../../pixel-calls/android")
val androidSdk = androidComponents.sdkComponents.sdkDirectory
val buildPixelHelper = tasks.register<BuildPixelHelper>("buildPixelHelper") {
    assets.set(layout.buildDirectory.dir("generated/pixel-assets"))
    val script = pixelBridge.file("build.sh")
    val helper = assets.file("pixel/helper.jar")
    inputs.file(script)
    inputs.dir(pixelBridge.dir("src"))
    inputs.file(androidSdk.map { it.file("platforms/android-36/android.jar") })
    environment("JAVA_HOME", System.getProperty("java.home"))
    environment("ANDROID_HOME", androidSdk.get().asFile)
    environment("ANDROID_PLATFORM", "android-36")
    environment("ANDROID_BUILD_TOOLS", "36.0.0")
    commandLine("bash", script.asFile, helper.get().asFile)
}
androidComponents.onVariants { variant ->
    variant.sources.java?.addStaticSourceDirectory(pixelBridge.dir("screening/src").asFile.absolutePath)
    variant.sources.assets?.addGeneratedSourceDirectory(buildPixelHelper, BuildPixelHelper::assets)
}

chaquopy {
    defaultConfig {
        version = "3.12"
        System.getenv("FROG_BUILD_PYTHON")?.takeIf { it.isNotBlank() }?.let { buildPython(it) }
        pip {
            install("websockets==17.0")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_11
    }
}

dependencies {

    implementation("androidx.core:core-ktx:1.9.0")
    implementation("androidx.appcompat:appcompat:1.6.0")
    implementation("com.google.android.material:material:1.7.0")
    implementation("androidx.work:work-runtime:2.12.0")
    implementation("com.google.android.gms:play-services-wearable:20.0.1")
    testImplementation("junit:junit:4.13.2")
    androidTestImplementation("androidx.test.ext:junit:1.1.5")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.5.1")
    implementation(project(":tauri-android"))
}
