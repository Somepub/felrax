package ee.felrax.rust.ime.glue;

import android.annotation.SuppressLint;
import android.app.Activity;
import android.content.Context;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.text.InputType;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.WindowInsets;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputContentInfo;
import android.view.inputmethod.InputMethodManager;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

@SuppressWarnings("NullableProblems")
@SuppressLint("ViewConstructor")
public class ImeView extends View {

    private static final boolean DEBUG = false;
    private static final String TAG = "ImeView";

    private native void nativeConnectionClosed(long id);

    private native void nativeViewportChanged();

    private native boolean nativeSendKeyEvent(long id, int keyCode);

    private native boolean nativePerformContextMenuAction(
        long id,
        int actionId
    );

    private native boolean nativePerformEditorAction(long id, int editorAction);

    private native boolean nativeBeginBatchEdit(long id);

    private native boolean nativeEndBatchEdit(long id);

    private native boolean nativeCommitText(
        long id,
        String text,
        int newCursorPosition
    );

    private native boolean nativeDeleteSurroundingText(
        long id,
        int beforeLength,
        int afterLength
    );

    private native boolean nativeDeleteSurroundingTextInCodePoints(
        long id,
        int beforeLength,
        int afterLength
    );

    private native boolean nativeSetComposingRegion(
        long id,
        int start,
        int end
    );

    private native boolean nativeSetComposingText(
        long id,
        String text,
        int newCursorPosition
    );

    private native boolean nativeSetSelection(long id, int start, int end);

    private native boolean nativeFinishComposingText(long id);

    private native String nativeGetSelectedText(long id);

    private native String nativeGetTextAfterCursor(long id, int n);

    private native String nativeGetTextBeforeCursor(long id, int n);

    private native int nativeGetCursorCapsMode(long id, int reqModes);

    private native boolean nativeRequestCursorUpdates(
        long id,
        int cursorUpdateMode
    );

    private final Activity activity;
    private final InputMethodManager imm;
    private final ViewTreeObserver.OnGlobalLayoutListener viewportLayoutListener =
        this::updateImeInsetBottom;
    private volatile int imeInsetBottom;
    private boolean viewportListenerInstalled;
    private InnerInputConnection activeConnection;

    private ImeView(Activity context) {
        super(context);
        activity = context;
        imm = (InputMethodManager) context.getSystemService(
            Context.INPUT_METHOD_SERVICE
        );
    }

    public static ImeView from(Activity activity) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            ViewGroup decorView = (ViewGroup) activity
                .getWindow()
                .getDecorView();
            for (int index = 0; index < decorView.getChildCount(); index++) {
                View view = decorView.getChildAt(index);
                if (view instanceof ImeView) {
                    ImeView imeView = (ImeView) view;
                    imeView.installViewportListener(decorView);
                    return imeView;
                }
            }
            ImeView view = new ImeView(activity);
            decorView.addView(view, 0);
            view.installViewportListener(decorView);
            return view;
        }

        final CompletableFuture<ImeView> future = new CompletableFuture<>();
        activity.runOnUiThread(() -> {
            ViewGroup decorView = (ViewGroup) activity
                .getWindow()
                .getDecorView();
            for (int index = 0; index < decorView.getChildCount(); index++) {
                View view = decorView.getChildAt(index);
                if (view instanceof ImeView) {
                    ImeView imeView = (ImeView) view;
                    imeView.installViewportListener(decorView);
                    future.complete(imeView);
                    return;
                }
            }
            ImeView view = new ImeView(activity);
            decorView.addView(view, 0);
            view.installViewportListener(decorView);
            future.complete(view);
        });
        try {
            return future.get(1000L, TimeUnit.MILLISECONDS);
        } catch (TimeoutException e) {
            throw new RuntimeException("Timed out creating IME view during activity transition", e);
        } catch (Exception e) {
            throw new RuntimeException(e);
        }
    }

    public int getImeInsetBottom() {
        return imeInsetBottom;
    }

    private void installViewportListener(View decorView) {
        if (viewportListenerInstalled) return;
        viewportListenerInstalled = true;
        decorView.getViewTreeObserver().addOnGlobalLayoutListener(viewportLayoutListener);
        decorView.post(() -> {
            requestApplyInsets();
            updateImeInsetBottom();
        });
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        requestApplyInsets();
        post(this::updateImeInsetBottom);
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        updateImeInsetBottom(insets);
        return super.onApplyWindowInsets(insets);
    }

    private void updateImeInsetBottom() {
        View decorView = activity.getWindow().getDecorView();
        updateImeInsetBottom(decorView.getRootWindowInsets());
    }

    private void updateImeInsetBottom(WindowInsets insets) {
        int inset;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            inset = insets == null || !insets.isVisible(WindowInsets.Type.ime())
                ? 0
                : insets.getInsets(WindowInsets.Type.ime()).bottom;
        } else {
            View decorView = activity.getWindow().getDecorView();
            Rect visible = new Rect();
            decorView.getWindowVisibleDisplayFrame(visible);
            inset = Math.max(0, decorView.getRootView().getHeight() - visible.bottom);
        }
        if (imeInsetBottom != inset) {
            imeInsetBottom = inset;
            nativeViewportChanged();
        }
    }

    public void activate(long id) {
        activity.runOnUiThread(() -> {
            activeConnection = new InnerInputConnection(id);
            setFocusable(true);
            setFocusableInTouchMode(true);

            if (hasFocus()) {
                imm.restartInput(this);
                imm.showSoftInput(this, 0);
            } else {
                requestFocus();
            }
            post(this::requestApplyInsets);
        });
    }

    public void hideKeyboard() {
        activity.runOnUiThread(() -> {
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
            post(this::requestApplyInsets);
        });
    }

    public void showKeyboard() {
        activity.runOnUiThread(() -> {
            if (activeConnection != null) {
                imm.showSoftInput(this, 0);
                post(this::requestApplyInsets);
            }
        });
    }

    public void deactivate(long id) {
        activity.runOnUiThread(() -> {
            if (
                activeConnection == null || activeConnection.connectionId != id
            ) {
                return;
            }
            activeConnection = null;
            setFocusable(false);
            setFocusableInTouchMode(false);
            clearFocus();
            imm.hideSoftInputFromWindow(getWindowToken(), 0);
            post(this::requestApplyInsets);
            nativeConnectionClosed(id);
        });
    }

    public void updateSelection(
        long id,
        int selectionStart,
        int selectionEnd,
        int compositionStart,
        int compositionEnd
    ) {
        activity.runOnUiThread(() -> {
            if (
                activeConnection == null || activeConnection.connectionId != id
            ) {
                return;
            }
            imm.updateSelection(
                this,
                selectionStart,
                selectionEnd,
                compositionStart,
                compositionEnd
            );
        });
    }

    @Override
    protected void onFocusChanged(
        boolean gainFocus,
        int direction,
        Rect previouslyFocusedRect
    ) {
        super.onFocusChanged(gainFocus, direction, previouslyFocusedRect);
        if (gainFocus) {
            imm.restartInput(this);
            post(() -> imm.showSoftInput(this, 0));
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return true;
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
        if (outAttrs != null) {
            outAttrs.inputType = InputType.TYPE_CLASS_TEXT;
            outAttrs.imeOptions =
                EditorInfo.IME_ACTION_DONE |
                EditorInfo.IME_FLAG_NO_EXTRACT_UI |
                EditorInfo.IME_FLAG_NO_FULLSCREEN;
        }
        if (DEBUG) Log.d(
            TAG,
            "onCreateInputConnection id=" +
                (activeConnection != null
                    ? activeConnection.connectionId
                    : "null")
        );
        return activeConnection;
    }

    private class InnerInputConnection implements InputConnection {

        final long connectionId;

        InnerInputConnection(long id) {
            connectionId = id;
        }

        @Override
        public void closeConnection() {
            deactivate(connectionId);
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() != KeyEvent.ACTION_DOWN) return false;
            return nativeSendKeyEvent(connectionId, event.getKeyCode());
        }

        @Override
        public boolean performContextMenuAction(int actionId) {
            return nativePerformContextMenuAction(connectionId, actionId);
        }

        @Override
        public boolean performEditorAction(int editorAction) {
            return nativePerformEditorAction(connectionId, editorAction);
        }

        @Override
        public boolean beginBatchEdit() {
            return nativeBeginBatchEdit(connectionId);
        }

        @Override
        public boolean endBatchEdit() {
            return nativeEndBatchEdit(connectionId);
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            if (text == null) return false;
            return nativeCommitText(
                connectionId,
                text.toString(),
                newCursorPosition
            );
        }

        @Override
        public boolean deleteSurroundingText(
            int beforeLength,
            int afterLength
        ) {
            return nativeDeleteSurroundingText(
                connectionId,
                beforeLength,
                afterLength
            );
        }

        @Override
        public boolean deleteSurroundingTextInCodePoints(
            int beforeLength,
            int afterLength
        ) {
            return nativeDeleteSurroundingTextInCodePoints(
                connectionId,
                beforeLength,
                afterLength
            );
        }

        @Override
        public boolean setSelection(int start, int end) {
            return nativeSetSelection(connectionId, start, end);
        }

        @Override
        public boolean setComposingRegion(int start, int end) {
            return nativeSetComposingRegion(connectionId, start, end);
        }

        @Override
        public boolean setComposingText(
            CharSequence text,
            int newCursorPosition
        ) {
            if (text == null) return false;
            return nativeSetComposingText(
                connectionId,
                text.toString(),
                newCursorPosition
            );
        }

        @Override
        public boolean finishComposingText() {
            return nativeFinishComposingText(connectionId);
        }

        @Override
        public ExtractedText getExtractedText(
            ExtractedTextRequest request,
            int flags
        ) {
            String before = nativeGetTextBeforeCursor(
                connectionId,
                Integer.MAX_VALUE
            );
            String selected = nativeGetSelectedText(connectionId);
            String after = nativeGetTextAfterCursor(
                connectionId,
                Integer.MAX_VALUE
            );
            if (before == null) before = "";
            if (selected == null) selected = "";
            if (after == null) after = "";

            ExtractedText result = new ExtractedText();
            result.text = before + selected + after;
            result.startOffset = 0;
            result.partialStartOffset = -1;
            result.partialEndOffset = -1;
            result.selectionStart = before.length();
            result.selectionEnd = before.length() + selected.length();
            result.flags = ExtractedText.FLAG_SINGLE_LINE;
            return result;
        }

        @Override
        public CharSequence getSelectedText(int flags) {
            return nativeGetSelectedText(connectionId);
        }

        @Override
        public CharSequence getTextAfterCursor(int n, int flags) {
            return nativeGetTextAfterCursor(connectionId, n);
        }

        @Override
        public CharSequence getTextBeforeCursor(int n, int flags) {
            return nativeGetTextBeforeCursor(connectionId, n);
        }

        @Override
        public int getCursorCapsMode(int reqModes) {
            return nativeGetCursorCapsMode(connectionId, reqModes);
        }

        @Override
        public boolean requestCursorUpdates(int cursorUpdateMode) {
            return nativeRequestCursorUpdates(connectionId, cursorUpdateMode);
        }

        @Override
        public boolean commitCompletion(CompletionInfo text) {
            return false;
        }

        @Override
        public boolean commitContent(
            InputContentInfo inputContentInfo,
            int flags,
            Bundle opts
        ) {
            return false;
        }

        @Override
        public boolean commitCorrection(CorrectionInfo correctionInfo) {
            return false;
        }

        @Override
        public Handler getHandler() {
            return null;
        }

        @Override
        public boolean clearMetaKeyStates(int states) {
            return false;
        }

        @Override
        public boolean reportFullscreenMode(boolean enabled) {
            return false;
        }

        @Override
        public boolean performPrivateCommand(String action, Bundle data) {
            return false;
        }
    }
}
