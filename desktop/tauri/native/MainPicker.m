#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <stdbool.h>

// A Main Only choice is owned by the actual initiating window. Never use
// the family/root chooser or a renderer-provided path as a default.
static BOOL ready(NSWindow *owner) {
    return owner && NSApp.isActive && NSApp.keyWindow == owner && owner.isVisible &&
           !owner.isMiniaturized && !owner.attachedSheet && !owner.sheetParent &&
           !NSApp.modalWindow;
}

// A closed NSWindow's address may be reused before the confirmation.
// Bind a process-local serial to that object without retaining the window.
uint64_t sg_main_owner(NSWindow *owner) {
    if (![NSThread isMainThread] || !ready(owner)) return 0;
    static char key;
    static uint64_t next;
    NSNumber *serial = objc_getAssociatedObject(owner, &key);
    if (!serial) {
        if (next == UINT64_MAX) return 0;
        serial = @(++next);
        objc_setAssociatedObject(owner, &key, serial, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    }
    return serial.unsignedLongLongValue;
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
    __block BOOL completed = NO;
    __block NSModalResponse response = NSModalResponseCancel;

    // Neither a retry nor the next step may borrow a still-attached sheet.
    // A completion and a cancellation can arrive in either order.
    void (^retire)(NSTimer *) = ^(NSTimer *timer) {
        NSWindow *window = parent;
        NSWindow *panel = shown;
        if (!pending || (panel && (panel.sheetParent || window.attachedSheet == panel))) return;
        [timer invalidate];
        void *answer = pending;
        pending = NULL;
        if (cancelling || stopped(answer) || response == NSModalResponseCancel) {
            finish(answer, 0, NULL, 0);
        } else if (ready(window)) {
            result(response, finish, answer);
        } else {
            finish(answer, -1, NULL, 0);
        }
    };
    NSTimer *timer = [NSTimer timerWithTimeInterval:0.10 repeats:YES block:^(NSTimer *timer) {
        NSWindow *window = parent;
        NSWindow *panel = shown;
        if (!pending) { [timer invalidate]; return; }
        if (!completed && !cancelling) {
            // The system chooser may temporarily own key status. Check
            // the original window again after AppKit restores focus.
            if (window.isVisible && !window.isMiniaturized && panel && !stopped(pending)) return;
            cancelling = YES;
            if (window && panel && window.attachedSheet == panel) {
                [window endSheet:panel returnCode:NSModalResponseCancel];
            }
        }
        retire(timer);
    }];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
    begin(^(NSModalResponse value) {
        // Let AppKit restore the key window before testing its identity.
        dispatch_async(dispatch_get_main_queue(), ^{
            completed = YES;
            response = value;
            retire(timer);
        });
    });
}

void sg_main_pick(NSWindow *owner, bool once, void *context, Stopped stopped, Answer finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, 0, NULL, 0); return;
        }
        NSOpenPanel *panel = NSOpenPanel.openPanel;
        panel.title = once ? @"Super Git — Open Main Once" : @"Super Git — Read Main Only";
        panel.message = once
            ? @"Select the main checkout itself. Review this one-time read next. The folder won't be registered."
            : @"Select the main checkout itself. Confirm the read scope next.";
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

// A default button takes Return and loses its previous Escape equivalent.
// Keep cancellation local to the review, including keypad Enter.
@interface SGMainPath : NSScrollView
@property(nonatomic, weak) NSButton *cancelButton;
@end

@implementation SGMainPath
- (BOOL)performKeyEquivalent:(NSEvent *)event {
    if (event.type == NSEventTypeKeyDown &&
        (event.keyCode == 53 || event.keyCode == 36 || event.keyCode == 76)) {
        NSButton *button = self.cancelButton;
        if (self.window && button.window == self.window && button.enabled) {
            [button performClick:nil];
            return YES;
        }
    }
    return [super performKeyEquivalent:event];
}
@end

static NSAlert *mainScope(NSString *chosen, NSString *exact, BOOL once) {
    if (!visiblePath(chosen) || !visiblePath(exact) || ![chosen.decomposedStringWithCanonicalMapping
             isEqualToString:exact.decomposedStringWithCanonicalMapping]) return nil;
    NSAlert *alert = [NSAlert new];
    alert.messageText = once ? @"Open this main checkout once?" : @"Read main checkout history only?";
    NSString *scope = once
        ? @"This one-time read will not register the checkout in your workspace."
        : @"Registration can later save one local record for this main.";
    alert.informativeText = [NSString stringWithFormat:
        @"%@\n\nSuper Git will verify the shared Git metadata and refs and copy objects into "
         @"temporary private storage to read the current HEAD. Linked records stay unverified. "
         @"Their checkout folders will not be opened.\n\nNo Git writes or network access.", scope];

    // Show the entire kernel spelling as plain text. A long path must not
    // be abbreviated or push either decision button off the screen.
    SGMainPath *scroll = [[SGMainPath alloc] initWithFrame:NSMakeRect(0, 0, 480, 72)];
    scroll.hasVerticalScroller = YES;
    scroll.borderType = NSBezelBorder;
    NSSize size = scroll.contentSize;
    NSTextView *path = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, size.width, size.height)];
    path.editable = NO;
    path.selectable = NO;
    path.richText = NO;
    path.automaticLinkDetectionEnabled = NO;
    path.verticallyResizable = YES;
    path.horizontallyResizable = NO;
    path.maxSize = NSMakeSize(size.width, CGFLOAT_MAX);
    path.textContainer.widthTracksTextView = YES;
    path.autoresizingMask = NSViewWidthSizable;
    path.font = [NSFont userFixedPitchFontOfSize:13];
    path.string = exact;
    scroll.documentView = path;
    alert.accessoryView = scroll;
    NSButton *cancel = [alert addButtonWithTitle:@"Cancel"];
    NSButton *accept = [alert addButtonWithTitle:once ? @"Open Main Once" : @"Read Main Only"];
    [alert layout];
    accept.keyEquivalent = @"";
    scroll.cancelButton = cancel;
    cancel.keyEquivalentModifierMask = 0;
    alert.window.defaultButtonCell = (NSButtonCell *)cancel.cell;
    alert.window.initialFirstResponder = cancel;
    return alert;
}

void sg_main_confirm(NSWindow *owner, bool once, const uint8_t *chosen, size_t chosenLen,
                     const uint8_t *exact, size_t exactLen, void *context,
                     Stopped stopped, Answer finish) {
    @autoreleasepool {
        if (![NSThread isMainThread] || !ready(owner) || stopped(context)) {
            finish(context, 0, NULL, 0); return;
        }
        if (!chosen || !chosenLen || chosenLen >= 1024 || !exact || !exactLen || exactLen >= 1024) {
            finish(context, -1, NULL, 0); return;
        }
        NSString *before = [[NSString alloc] initWithBytes:chosen length:chosenLen encoding:NSUTF8StringEncoding];
        NSString *path = [[NSString alloc] initWithBytes:exact length:exactLen encoding:NSUTF8StringEncoding];
        NSAlert *alert = mainScope(before, path, once);
        if (!alert || !ready(owner) || stopped(context)) {
            finish(context, alert ? 0 : -1, NULL, 0); return;
        }
        present(owner, alert.window, context, stopped, finish, ^(void (^done)(NSModalResponse)) {
            [alert beginSheetModalForWindow:owner completionHandler:done];
        }, ^(NSModalResponse response, Answer deliver, void *answer) {
            deliver(answer, response == NSAlertSecondButtonReturn ? 1 : 0, NULL, 0);
        });
        if (owner.attachedSheet == alert.window) {
            [alert.window makeFirstResponder:alert.buttons.firstObject];
        }
    }
}
