#import <AppKit/AppKit.h>
#include <stdbool.h>

// A Main Only choice is owned by the actual initiating window. Never use
// the family/root chooser or a renderer-provided path as a default.
static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !NSApp.modalWindow;
}

// Keep prompt text literal, single-line and visibly distinguishable.
static BOOL visiblePath(NSString *path) {
    if (!path.length) return NO;
    NSMutableCharacterSet *hidden = [NSCharacterSet.controlCharacterSet mutableCopy];
    [hidden formUnionWithCharacterSet:NSCharacterSet.illegalCharacterSet];
    [hidden formUnionWithCharacterSet:NSCharacterSet.whitespaceAndNewlineCharacterSet];
    [hidden removeCharactersInString:@" "];
    return [path rangeOfCharacterFromSet:hidden].location == NSNotFound;
}

typedef void (*Answer)(void *, int, const uint8_t *, size_t);
typedef bool (*Stopped)(const void *);

static void present(NSWindow *owner, NSWindow *sheet, void *context, Stopped stopped,
                    Answer finish, void (^begin)(void (^)(NSModalResponse)),
                    void (^result)(NSModalResponse, Answer, void *)) {
    __block void *pending = context;
    __weak NSWindow *parent = owner;
    __weak NSWindow *shown = sheet;
    __block BOOL cancelling = NO;
    NSTimer *timer = [NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer) {
        NSWindow *window = parent;
        NSWindow *panel = shown;
        if (!pending) { [timer invalidate]; return; }
        if (window.isVisible && !window.isMiniaturized && panel && !stopped(pending)) return;
        cancelling = YES;
        [timer invalidate];
        if (window && panel && window.attachedSheet == panel) {
            [window endSheet:panel returnCode:NSModalResponseCancel];
        }
        // Completion owns the reply; do not unlock a future picker before
        // the old modal has detached. If already detached, retire it here.
        if (!window || !panel || window.attachedSheet != panel) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (!pending) return;
                void *answer = pending; pending = NULL;
                finish(answer, 0, NULL, 0);
            });
        }
    }];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
    begin(^(NSModalResponse response) {
        [timer invalidate];
        dispatch_async(dispatch_get_main_queue(), ^{
            if (!pending) return;
            void *answer = pending; pending = NULL;
            if (cancelling || stopped(answer) || response == NSModalResponseCancel) {
                finish(answer, 0, NULL, 0);
            } else if (ready(parent)) {
                result(response, finish, answer);
            } else {
                finish(answer, -1, NULL, 0);
            }
        });
    });
}

void sg_main_pick(NSWindow *owner, void *context, Stopped stopped, Answer finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, 0, NULL, 0); return;
        }
        NSOpenPanel *panel = NSOpenPanel.openPanel;
        panel.title = @"Super Git — Read Main Only";
        panel.message = @"Select the main checkout itself. Confirm the read scope next.";
        panel.prompt = @"Review";
        panel.canChooseFiles = NO;
        panel.canChooseDirectories = YES;
        panel.canCreateDirectories = NO;
        panel.allowsMultipleSelection = NO;
        panel.resolvesAliases = NO;
        present(owner, panel, context, stopped, finish, ^(void (^done)(NSModalResponse)) {
            [panel beginSheetModalForWindow:owner completionHandler:done];
        }, ^(NSModalResponse response, Answer deliver, void *answer) {
            NSURL *url = panel.URL;
            NSString *path = url.path;
            NSData *data = [path dataUsingEncoding:NSUTF8StringEncoding];
            if (response != NSModalResponseOK || !url.isFileURL || url.host.length ||
                !visiblePath(path) || !data.length || data.length >= 1024) {
                deliver(answer, -1, NULL, 0); return;
            }
            deliver(answer, 1, data.bytes, data.length);
        });
    }
}

void sg_main_confirm(NSWindow *owner, const uint8_t *chosen, size_t chosenLen,
                     const uint8_t *exact, size_t exactLen, void *context,
                     Stopped stopped, Answer finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, 0, NULL, 0); return;
        }
        NSString *before = [[NSString alloc] initWithBytes:chosen length:chosenLen encoding:NSUTF8StringEncoding];
        NSString *path = [[NSString alloc] initWithBytes:exact length:exactLen encoding:NSUTF8StringEncoding];
        if (!visiblePath(before) || !visiblePath(path) || ![before.decomposedStringWithCanonicalMapping
                 isEqualToString:path.decomposedStringWithCanonicalMapping]) {
            finish(context, -1, NULL, 0); return;
        }
        NSAlert *alert = [NSAlert new];
        alert.messageText = @"Read main checkout history only?";
        alert.informativeText = [NSString stringWithFormat:@"%@\n\nSuper Git will verify the shared Git metadata and objects to read the current HEAD. Linked records stay unverified. Their checkout folders will not be opened.\n\nNo Git writes or network access. Registration can later save one local record for this main.", path];
        NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
        NSButton *accept = [alert addButtonWithTitle:@"Read Main Only"];
        [alert layout];
        accept.keyEquivalent = @"";
        cancel.keyEquivalent = @"\033";
        cancel.keyEquivalentModifierMask = 0;
        alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;
        present(owner, alert.window, context, stopped, finish, ^(void (^done)(NSModalResponse)) {
            [alert beginSheetModalForWindow:owner completionHandler:done];
        }, ^(NSModalResponse response, Answer deliver, void *answer) {
            deliver(answer, response == NSAlertSecondButtonReturn ? 1 : 0, NULL, 0);
        });
    }
}
