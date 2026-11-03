package ee.felrax.android

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Matrix
import android.media.ExifInterface
import android.net.Uri
import android.os.Bundle
import android.system.Os
import android.provider.MediaStore
import android.util.Log
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import java.io.File
import java.io.FileOutputStream

object FelraxImageCapture {
    internal const val TAG = "FelraxImageCapture"
    internal const val EXTRA_MODE = "ee.felrax.android.image_capture.MODE"
    internal const val MODE_CAPTURE = "capture"
    internal const val MODE_PICK = "pick"
    internal const val MAX_IMAGE_BYTES = 32L * 1024L * 1024L

    @Volatile
    private var selectionResult: String? = null

    @JvmStatic
    fun capture(context: Context) = launch(context, MODE_CAPTURE)

    @JvmStatic
    fun open(context: Context) = launch(context, MODE_PICK)

    @JvmStatic
    fun pollResult(): String? = synchronized(this) {
        selectionResult.also { selectionResult = null }
    }

    @JvmStatic
    fun complete(result: String) = synchronized(this) {
        selectionResult = result
    }

    private fun launch(context: Context, mode: String) {
        selectionResult = null
        try {
            context.startActivity(
                Intent(context, FelraxImagePickerActivity::class.java)
                    .putExtra(EXTRA_MODE, mode)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            )
        } catch (error: Throwable) {
            Log.e(TAG, "Unable to start image ${if (mode == MODE_CAPTURE) "capture" else "picker"}", error)
            complete("error:${error.message ?: "Unable to open image capture."}")
        }
    }
}

private const val REQUEST_CAPTURE = 1
private const val REQUEST_PICK_IMAGE = 2
private const val REQUEST_CAMERA_PERMISSION = 3
private const val MAX_CAMERA_SOURCE_PIXELS = 200_000_000L
private const val MAX_CAMERA_DECODE_PIXELS = 4_194_304L
private const val MAX_CAMERA_EDGE = 2048
private const val MAX_CAMERA_SOURCE_BYTES = 128L * 1024L * 1024L

class FelraxImagePickerActivity : Activity() {
    private var mode: String = FelraxImageCapture.MODE_PICK
    private var capturePath: String? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        mode = intent.getStringExtra(FelraxImageCapture.EXTRA_MODE) ?: FelraxImageCapture.MODE_PICK
        if (mode == FelraxImageCapture.MODE_CAPTURE && ContextCompat.checkSelfPermission(
                this,
                Manifest.permission.CAMERA,
            ) != PackageManager.PERMISSION_GRANTED
        ) {
            requestPermissions(arrayOf(Manifest.permission.CAMERA), REQUEST_CAMERA_PERMISSION)
        } else {
            launchRequestedAction()
        }
    }

    private fun launchRequestedAction() {
        if (mode == FelraxImageCapture.MODE_CAPTURE) launchCapture() else launchPicker()
    }

    private fun launchCapture() {
        val destination = File(cacheDir, "felrax-camera-${System.nanoTime()}.jpg")
        val outputUri = try {
            FileProvider.getUriForFile(this, "$packageName.fileprovider", destination)
        } catch (error: Throwable) {
            destination.delete()
            fail("Unable to prepare camera capture.", error)
            return
        }
        val intent = Intent(MediaStore.ACTION_IMAGE_CAPTURE).apply {
            putExtra(MediaStore.EXTRA_OUTPUT, outputUri)
            addFlags(Intent.FLAG_GRANT_WRITE_URI_PERMISSION or Intent.FLAG_GRANT_READ_URI_PERMISSION)
            clipData = android.content.ClipData.newRawUri("Felrax image", outputUri)
        }
        capturePath = destination.absolutePath
        try {
            startActivityForResult(intent, REQUEST_CAPTURE)
        } catch (error: ActivityNotFoundException) {
            destination.delete()
            capturePath = null
            fail("No camera app is available.", error)
        } catch (error: Throwable) {
            destination.delete()
            capturePath = null
            fail("Unable to open the camera.", error)
        }
    }

    private fun launchPicker() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "image/*"
        }
        try {
            startActivityForResult(intent, REQUEST_PICK_IMAGE)
        } catch (error: ActivityNotFoundException) {
            fail("No image picker is available.", error)
        } catch (error: Throwable) {
            fail("Unable to open the image picker.", error)
        }
    }

    @Deprecated("Uses the platform activity-result callback for camera compatibility")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        when (requestCode) {
            REQUEST_CAPTURE -> finishCapture(resultCode)
            REQUEST_PICK_IMAGE -> finishPicker(resultCode, data?.data)
        }
    }

    private fun finishCapture(resultCode: Int) {
        val path = capturePath
        capturePath = null
        if (resultCode != RESULT_OK || path == null) {
            path?.let { File(it).delete() }
            FelraxImageCapture.complete("cancelled")
            finish()
            return
        }
        val captured = File(path)
        if (!captured.isFile || captured.length() == 0L) {
            captured.delete()
            fail("The camera did not return an image.")
            return
        }
        try {
            normalizeCapturedImage(captured)
        } catch (error: Throwable) {
            captured.delete()
            fail(error.message ?: "Unable to process the camera image.", error)
            return
        }
        when {
            captured.length() > FelraxImageCapture.MAX_IMAGE_BYTES -> {
                captured.delete()
                fail("Captured image is larger than 32 MiB.")
            }
            else -> {
                FelraxImageCapture.complete(captured.absolutePath)
                finish()
            }
        }
    }

    private fun normalizeCapturedImage(file: File) {
        if (file.length() > MAX_CAMERA_SOURCE_BYTES) {
            error("Camera image file is too large to process.")
        }

        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file.absolutePath, bounds)
        val width = bounds.outWidth
        val height = bounds.outHeight
        if (width <= 0 || height <= 0 || width.toLong() * height > MAX_CAMERA_SOURCE_PIXELS) {
            error("Camera returned an unsupported image size.")
        }

        var sampleSize = 1
        while (true) {
            val decodedWidth = (width + sampleSize - 1L) / sampleSize
            val decodedHeight = (height + sampleSize - 1L) / sampleSize
            if (
                maxOf(decodedWidth, decodedHeight) <= MAX_CAMERA_EDGE &&
                decodedWidth * decodedHeight <= MAX_CAMERA_DECODE_PIXELS
            ) {
                break
            }
            sampleSize *= 2
        }

        if (sampleSize == 1) return

        val bitmap = BitmapFactory.decodeFile(
            file.absolutePath,
            BitmapFactory.Options().apply {
                inSampleSize = sampleSize
                inPreferredConfig = Bitmap.Config.ARGB_8888
            },
        ) ?: error("Unable to decode the camera image.")
        val normalizedFile = File(file.parentFile, "${file.name}.normalized")
        var outputBitmap: Bitmap = bitmap
        try {
            val orientation = runCatching {
                ExifInterface(file.absolutePath).getAttributeInt(
                    ExifInterface.TAG_ORIENTATION,
                    ExifInterface.ORIENTATION_NORMAL,
                )
            }.getOrDefault(ExifInterface.ORIENTATION_NORMAL)
            val matrix = Matrix()
            when (orientation) {
                ExifInterface.ORIENTATION_FLIP_HORIZONTAL -> matrix.setScale(-1f, 1f)
                ExifInterface.ORIENTATION_ROTATE_180 -> matrix.setRotate(180f)
                ExifInterface.ORIENTATION_FLIP_VERTICAL -> matrix.setScale(1f, -1f)
                ExifInterface.ORIENTATION_TRANSPOSE -> {
                    matrix.setRotate(90f)
                    matrix.postScale(-1f, 1f)
                }
                ExifInterface.ORIENTATION_ROTATE_90 -> matrix.setRotate(90f)
                ExifInterface.ORIENTATION_TRANSVERSE -> {
                    matrix.setRotate(270f)
                    matrix.postScale(-1f, 1f)
                }
                ExifInterface.ORIENTATION_ROTATE_270 -> matrix.setRotate(270f)
            }
            if (!matrix.isIdentity) {
                outputBitmap = Bitmap.createBitmap(
                    bitmap,
                    0,
                    0,
                    bitmap.width,
                    bitmap.height,
                    matrix,
                    true,
                )
            }
            FileOutputStream(normalizedFile).use { output ->
                check(outputBitmap.compress(Bitmap.CompressFormat.JPEG, 90, output)) {
                    "Unable to compress the camera image."
                }
            }
            Os.rename(normalizedFile.absolutePath, file.absolutePath)
        } finally {
            if (outputBitmap !== bitmap) outputBitmap.recycle()
            bitmap.recycle()
            normalizedFile.delete()
        }
    }

    private fun finishPicker(resultCode: Int, uri: Uri?) {
        if (resultCode != RESULT_OK || uri == null) {
            FelraxImageCapture.complete("cancelled")
            finish()
            return
        }
        val destination = File(cacheDir, "felrax-image-${System.nanoTime()}.import")
        try {
            val input = contentResolver.openInputStream(uri)
                ?: error("Unable to read the selected image.")
            input.use { source ->
                destination.outputStream().use { output ->
                    val buffer = ByteArray(DEFAULT_BUFFER_SIZE)
                    var total = 0L
                    while (true) {
                        val count = source.read(buffer)
                        if (count < 0) break
                        total += count
                        if (total > FelraxImageCapture.MAX_IMAGE_BYTES) {
                            error("Selected image is larger than 32 MiB.")
                        }
                        output.write(buffer, 0, count)
                    }
                }
            }
            FelraxImageCapture.complete(destination.absolutePath)
            finish()
        } catch (error: Throwable) {
            destination.delete()
            fail(error.message ?: "Unable to import the selected image.", error)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode != REQUEST_CAMERA_PERMISSION) return
        if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
            launchCapture()
        } else {
            fail("Camera permission is required to capture an image.")
        }
    }

    private fun fail(message: String, error: Throwable? = null) {
        if (error == null) {
            Log.e(FelraxImageCapture.TAG, message)
        } else {
            Log.e(FelraxImageCapture.TAG, message, error)
        }
        FelraxImageCapture.complete("error:$message")
        finish()
    }
}
