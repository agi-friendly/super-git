#import <AppKit/AppKit.h>
#include <stdbool.h>

static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !NSApp.modalWindow;
}

// Setting AppKit's default button assigns Return, replacing any previous
// Escape equivalent on that button. Keep Escape in this sheet's responder
// hierarchy so no other window or application needs a key monitor.
@interface SGWriterReview : NSScrollView
@property(nonatomic, weak) NSButton *cancelButton;
@end

@implementation SGWriterReview
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown && event.keyCode == 53 &&
        !(event.modifierFlags & (NSEventModifierFlagCommand | NSEventModifierFlagControl |
                                 NSEventModifierFlagOption | NSEventModifierFlagShift))) {
        NSButton *button = self.cancelButton;
        if (self.window && button.window == self.window && button.enabled) {
            [button performClick:nil];
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
@end

// Display the complete native review as literal text. Long patches scroll
// within the sheet rather than pushing its decision buttons off screen.
static SGWriterReview *reviewBody(NSString *text) {
    SGWriterReview *scroll = [[SGWriterReview alloc] initWithFrame:NSMakeRect(0, 0, 550, 240)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSSize size = scroll.contentSize;
    NSTextView *body = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, size.width, size.height)];
    body.editable = NO;
    body.richText = NO;
    body.automaticLinkDetectionEnabled = NO;
    body.verticallyResizable = YES;
    body.horizontallyResizable = NO;
    body.maxSize = NSMakeSize(size.width, CGFLOAT_MAX);
    body.textContainer.widthTracksTextView = YES;
    body.autoresizingMask = NSViewWidthSizable;
    body.font = [NSFont userFixedPitchFontOfSize:12];
    body.string = text;
    scroll.documentView = body;
    return scroll;
}

// The question numbers are private to writer/prompt.rs. The affirmative
// button never gets a default key, including the second replacement step.
static NSAlert *reviewAlert(int question, NSString *text) {
    NSAlert *alert = [NSAlert new];
    NSString *action;
    switch (question) {
        case 1:
            alert.messageText = @"Stage the reviewed working versions?";
            alert.informativeText = @"Update the index in this worktree. No commit will be made.";
            action = @"Stage";
            break;
        case 2:
            alert.messageText = @"Review working versions for staging";
            alert.informativeText = @"Some files already have staged changes. Continue to review the replacement before staging.";
            action = @"Continue…";
            break;
        case 3:
            alert.messageText = @"Replace existing staged versions?";
            alert.informativeText = @"This replaces the indicated index entries with the reviewed working versions. Files on disk stay unchanged.";
            action = @"Replace and Stage";
            break;
        case 4:
            alert.messageText = @"Commit the reviewed staged versions?";
            alert.informativeText = @"Create one local commit on the indicated branch. Other changes stay in place. Nothing will be pushed.";
            action = @"Commit Locally";
            break;
        default:
            return nil;
    }
    SGWriterReview *body = reviewBody(text);
    alert.accessoryView = body;
    NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
    NSButton *accept = [alert addButtonWithTitle:action];
    [alert layout];
    accept.keyEquivalent = @"";
    body.cancelButton = cancel;
    cancel.keyEquivalentModifierMask = 0;
    // Default activation and keyboard focus are separate in AppKit.
    // Never start a new question with the action as its first responder.
    alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;
    alert.window.initialFirstResponder = cancel;
    return alert;
}

void sg_writer_consent(NSWindow *owner, int question, const uint8_t *bytes, size_t length,
                       void *context, bool (*stopped)(const void *), void (*finish)(void *, bool)) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, false);
            return;
        }
        NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        NSAlert *alert = text.length ? reviewAlert(question, text) : nil;
        if (!alert || !ready(owner) || stopped(context)) {
            finish(context, false);
            return;
        }

        // AppKit may still deliver a completion after cancellation or close.
        // Clear ownership before ending a sheet, including reentrant callbacks.
        __block void *pending = context;
        void (^resolve)(bool) = ^(bool accepted) {
            if (!pending) return;
            void *answer = pending;
            pending = NULL;
            finish(answer, accepted);
        };
        __weak NSWindow *parent = owner;
        __weak NSWindow *presented = alert.window;
        __block BOOL cancelling = NO;
        NSTimer *timer = [NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer) {
            NSWindow *window = parent;
            NSWindow *sheet = presented;
            if (!pending) { [timer invalidate]; return; }
            if (NSApp.isActive && window.isVisible && !window.isMiniaturized &&
                sheet && window.attachedSheet == sheet && !stopped(pending)) return;
            cancelling = YES;
            [timer invalidate];
            if (window && sheet && window.attachedSheet == sheet) {
                [window endSheet:sheet returnCode:NSModalResponseCancel];
            }
            // A retry cannot borrow a sheet still attached to the old owner.
            // After unbinding, either completion or this fallback resolves once.
            if (!window || !sheet || window.attachedSheet != sheet) {
                dispatch_async(dispatch_get_main_queue(), ^{ resolve(false); });
            }
        }];
        [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
        [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response) {
            [timer invalidate];
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!pending) return;
                resolve(!cancelling && !stopped(pending) &&
                        response == NSAlertSecondButtonReturn && ready(parent));
            });
        }];
        if (pending && owner.attachedSheet == alert.window) {
            [alert.window makeFirstResponder:alert.buttons.firstObject];
        }
    }
}
