#import <AppKit/AppKit.h>
#include <stdbool.h>

static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !owner.sheetParent &&
           !NSApp.modalWindow;
}

// The fixture labels and the scope are native constants. The only variable
// text is the verified SHA-1 of the exact checkout chosen for this read.
void sg_partial_consent(NSWindow *owner, bool linked, const uint8_t *head, size_t length,
                        void *context, bool (*stopped)(const void *), void (*finish)(void *, bool)) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context) || !head || length != 40) {
            finish(context, false);
            return;
        }
        NSString *tip = [[NSString alloc] initWithBytes:head length:length encoding:NSASCIIStringEncoding];
        NSCharacterSet *hex = [NSCharacterSet characterSetWithCharactersInString:@"0123456789abcdef"];
        if (!tip || [tip rangeOfCharacterFromSet:hex.invertedSet].location != NSNotFound) {
            finish(context, false);
            return;
        }
        NSAlert *alert = [NSAlert new];
        alert.messageText = linked ? @"Read Linked history on topic?" : @"Read Main history on main?";
        alert.informativeText = [NSString stringWithFormat:
            @"Practice checkout only\nHEAD  %@\n\nSuper Git will verify Main's shared Git metadata "
             @"and refs, then copy the objects to temporary private storage to read this history. "
             @"Other linked folders stay closed.\n\nNo registration, Git writes or network access.", tip];
        NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
        NSButton *accept = [alert addButtonWithTitle:linked ? @"Read Linked Only" : @"Read Main Only"];
        [alert layout];
        accept.keyEquivalent = @"";
        cancel.keyEquivalent = @"\033";
        cancel.keyEquivalentModifierMask = 0;
        alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;

        if (!ready(owner) || stopped(context)) {
            finish(context, false);
            return;
        }
        // Cancellation and AppKit's deferred completion can both run.
        // Consume the Rust context once, on this same main run loop.
        __block void *pending = context;
        void (^resolve)(bool) = ^(bool accepted) {
            if (!pending) return;
            void *answer = pending;
            pending = NULL;
            finish(answer, accepted);
        };
        __weak NSWindow *parent = owner;
        __weak NSWindow *presented = alert.window;
        NSTimer *timer = [NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer) {
            NSWindow *window = parent;
            NSWindow *sheet = presented;
            if (pending && window.isVisible && !window.isMiniaturized && sheet && NSApp.isActive &&
                (NSApp.keyWindow == sheet || NSApp.keyWindow == window) && !stopped(pending)) return;

            [timer invalidate];
            if (window && sheet && window.attachedSheet == sheet) {
                [window endSheet:sheet returnCode:NSModalResponseCancel];
            }
            resolve(false);
        }];
        [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
        [alert beginSheetModalForWindow:owner completionHandler:^(NSModalResponse response) {
            [timer invalidate];
            // Wait until AppKit can restore the exact initiating window as key.
            dispatch_async(dispatch_get_main_queue(), ^{
                resolve(response == NSAlertSecondButtonReturn && ready(parent));
            });
        }];
    }
}
