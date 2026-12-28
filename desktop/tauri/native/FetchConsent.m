#import <AppKit/AppKit.h>
#include <stdbool.h>

static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !NSApp.modalWindow;
}

// Display the complete native review as literal text. Long ref names must
// remain inspectable without moving the decision buttons off screen.
static NSScrollView *reviewBody(NSString *text) {
    NSScrollView *scroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 550, 240)];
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

// The transport numbers are private to fetch/consent.rs. A Return key
// carried over from the log must never authorize a transfer.
static NSAlert *reviewAlert(int transport, NSString *text) {
    NSAlert *alert = [NSAlert new];
    switch (transport) {
        case 1:
            alert.messageText = @"Fetch from the local Practice repository?";
            alert.informativeText = @"Read the local bare repository and update the listed tracking refs. No network connection is needed.";
            break;
        case 2:
            alert.messageText = @"Fetch from the Practice HTTPS server?";
            alert.informativeText = @"Connect to the test server on this Mac and update the listed tracking refs. No personal credentials are used.";
            break;
        default:
            return nil;
    }
    alert.accessoryView = reviewBody(text);
    NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
    NSButton *accept = [alert addButtonWithTitle:@"Fetch Once"];
    [alert layout];
    accept.keyEquivalent = @"";
    cancel.keyEquivalent = @"\033";
    cancel.keyEquivalentModifierMask = 0;
    alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;
    return alert;
}

void sg_fetch_consent(NSWindow *owner, int transport, const uint8_t *bytes, size_t length,
                      void *context, bool (*stopped)(const void *), void (*finish)(void *, bool)) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, false);
            return;
        }
        NSString *text = [[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
        NSAlert *alert = text.length ? reviewAlert(transport, text) : nil;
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
        NSTimer *timer = [NSTimer timerWithTimeInterval:0.15 repeats:YES block:^(NSTimer *timer) {
            NSWindow *window = parent;
            NSWindow *sheet = presented;
            // AppKit can detach a closing sheet before delivering its answer.
            if (pending && window.isVisible && !window.isMiniaturized && sheet && !stopped(pending)) return;
            [timer invalidate];
            resolve(false);
            if (window && sheet && window.attachedSheet == sheet) {
                [window endSheet:sheet returnCode:NSModalResponseCancel];
            }
        }];
        [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
        [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response) {
            [timer invalidate];
            // Wait for AppKit to restore the initiating window's key status.
            dispatch_async(dispatch_get_main_queue(), ^{
                resolve(response == NSAlertSecondButtonReturn && ready(parent));
            });
        }];
    }
}
