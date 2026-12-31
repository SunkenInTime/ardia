package com.ardia.android.browse

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.provider.MediaStore
import android.webkit.MimeTypeMap
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.withResumed
import com.ardia.browser.PageRequest
import com.ardia.browser.SitePermission
import com.ardia.browsing.CaptureFiles
import com.ardia.browsing.FileChooserPlan
import com.ardia.browsing.PickedFiles
import com.ardia.browsing.UploadChoice
import com.ardia.browsing.UploadRoute
import com.ardia.phone.SitePermissionGate
import kotlinx.coroutines.launch

class FileUploads(private val host: ComponentActivity) {
    private class Upload(val request: PageRequest, val allowsMultiple: Boolean, val plan: FileChooserPlan) {
        var captures = emptyList<Uri>()
    }

    private var current: Upload? = null

    private val askForCamera = host.registerForActivityResult(ActivityResultContracts.RequestPermission()) { allowed ->
        val upload = current ?: return@registerForActivityResult
        host.lifecycleScope.launch {
            host.lifecycle.withResumed { if (current === upload) open(upload, allowed) }
        }
    }

    private val pick = host.registerForActivityResult(ActivityResultContracts.StartActivityForResult(), ::finish)

    fun choose(request: PageRequest) {
        val kind = request.kind as? PageRequest.Kind.FileChooser ?: return
        if (current != null) {
            if (current?.request !== request) request.dismiss()
            return
        }
        val plan = FileChooserPlan.of(kind.acceptTypes, kind.prefersCapture, MimeTypeMap.getSingleton()::getMimeTypeFromExtension)
        val upload = Upload(request, kind.allowsMultiple, plan)
        current = upload
        val needsCamera = plan.route(cameraAllowed = true) != UploadRoute.Files
        if (needsCamera && !SitePermissionGate.holds(host, SitePermission.Camera)) {
            askForCamera.launch(Manifest.permission.CAMERA)
        } else {
            open(upload, cameraAllowed = true)
        }
    }

    private fun open(upload: Upload, cameraAllowed: Boolean) {
        if (upload.request.isAnswered) {
            current = null
            return
        }
        val started = when (upload.plan.route(cameraAllowed)) {
            UploadRoute.Files -> false
            UploadRoute.Photo -> start(photo(upload))
            UploadRoute.Video -> start(video(upload))
            UploadRoute.Menu -> start(menu(upload))
        }
        if (started || start(files(upload))) return
        current = null
        upload.captures.forEach { CaptureFiles.discard(host, it) }
        upload.request.dismiss()
    }

    private fun start(intent: Intent): Boolean = try {
        pick.launch(intent)
        true
    } catch (error: ActivityNotFoundException) {
        false
    }

    private fun files(upload: Upload): Intent {
        val types = upload.plan.documentTypes
        return if (upload.allowsMultiple) {
            ActivityResultContracts.OpenMultipleDocuments().createIntent(host, types)
        } else {
            ActivityResultContracts.OpenDocument().createIntent(host, types)
        }
    }

    private fun menu(upload: Upload): Intent {
        val cameras = listOfNotNull(
            if (upload.plan.offersPhoto) photo(upload) else null,
            if (upload.plan.offersVideo) video(upload) else null,
        )
        return Intent.createChooser(files(upload), null).putExtra(Intent.EXTRA_INITIAL_INTENTS, cameras.toTypedArray())
    }

    private fun photo(upload: Upload) = camera(upload, MediaStore.ACTION_IMAGE_CAPTURE, "jpg")

    private fun video(upload: Upload) = camera(upload, MediaStore.ACTION_VIDEO_CAPTURE, "mp4")

    private fun camera(upload: Upload, action: String, extension: String): Intent {
        val output = CaptureFiles.create(host, extension)
        upload.captures += output
        return Intent(action).putExtra(MediaStore.EXTRA_OUTPUT, output).apply {
            clipData = ClipData.newRawUri(null, output)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
        }
    }

    private fun finish(result: ActivityResult) {
        val upload = current ?: return
        current = null
        val chosen = if (!upload.request.isAnswered && result.resultCode == Activity.RESULT_OK) {
            UploadChoice.of(picked(result.data), upload.captures, upload.allowsMultiple) { CaptureFiles.isFilled(host, it) }
        } else {
            emptyList()
        }
        val capture = upload.captures.firstOrNull { it in chosen }
        val answer = if (chosen.isEmpty()) PageRequest.Answer.Dismissed else PickedFiles.answer(host, chosen, capture)
        val delivered = upload.request.tryAnswer(answer)
        upload.captures.filterNot { delivered && it == capture }.forEach { CaptureFiles.discard(host, it) }
    }

    private fun picked(data: Intent?): List<Uri> {
        val clip = data?.clipData
        val several = if (clip == null) emptyList() else (0 until clip.itemCount).mapNotNull { clip.getItemAt(it).uri }
        return listOfNotNull(data?.data) + several
    }
}
