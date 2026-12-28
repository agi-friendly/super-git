#import <AppKit/AppKit.h>

// The OS owns the choice. Never synthesize it from a form, a default folder
// or an earlier run. The path exists only in this process.
int sg_choose_patch(NSWindow *owner, const char *message, char *output, size_t capacity) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !NSApp.isActive || !owner || owner != NSApp.keyWindow ||
            !owner.isVisible || owner.attachedSheet || NSApp.modalWindow) return -1;
        NSSavePanel *panel = NSSavePanel.savePanel;
        panel.title = @"Save committed patch";
        panel.message = [NSString stringWithUTF8String:message];
        panel.nameFieldStringValue = @"commit.patch";
        panel.extensionHidden = NO;
        panel.canSelectHiddenExtension = NO;
        panel.canCreateDirectories = NO;
        panel.showsTagField = NO;
        if ([panel runModal] != NSModalResponseOK) return 0;
        NSURL *url = panel.URL;
        if (!owner.isVisible || !url.isFileURL || url.host.length ||
            ![url getFileSystemRepresentation:output maxLength:capacity]) return -1;
        return 1;
    }
}
