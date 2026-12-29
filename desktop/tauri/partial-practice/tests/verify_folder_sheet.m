// Compile as a command-line tool. The component stays offscreen, and no
// application events, filesystem requests or live consent callbacks run.
#import "../native/Consent.m"

@interface SGFolderCounter : NSObject
@property(nonatomic) unsigned cancelled;
@property(nonatomic) unsigned accepted;
@end

@implementation SGFolderCounter
- (void)cancel:(id)sender { self.cancelled++; }
- (void)accept:(id)sender { self.accepted++; }
@end

static NSEvent *key(unsigned short code, NSString *characters) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                      modifierFlags:0 timestamp:0 windowNumber:0 context:nil
                         characters:characters charactersIgnoringModifiers:characters
                          isARepeat:NO keyCode:code];
}

static const uint8_t first[] = "0123456789abcdef0123456789abcdef01234567";
static const uint8_t second[] = "abcdef0123456789abcdef0123456789abcdef01";

static NSAlert *example(NSString *primary, NSString *linked) {
    NSData *a = [primary dataUsingEncoding:NSUTF8StringEncoding];
    NSData *b = [linked dataUsingEncoding:NSUTF8StringEncoding];
    return folderReview(a.bytes, a.length, b.bytes, b.length, first, second);
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        if (app.activationPolicy != NSApplicationActivationPolicyProhibited || app.isActive) return 1;

        // Literal URL delimiters and an encoded slash must round-trip as
        // original bytes, without treating the supplied text as URL syntax.
        NSString *prefix = @"/synthetic/Example #1 %2F";
        NSString *primary = [prefix stringByAppendingString:@"/main-parent/main"];
        NSString *linked = [prefix stringByAppendingString:@"/selected/linked"];
        if (example(primary, @"/synthetic/Example #2 %2F/selected/linked") ||
            example(primary, [prefix stringByAppendingString:@"/selected/moved"]) ||
            example(@"/x/../y/main-parent/main", @"/x/../y/selected/linked") ||
            example(@"/x//y/main-parent/main", @"/x//y/selected/linked") ||
            example(@"x/main-parent/main", @"x/selected/linked") ||
            example(@"/x\n/main-parent/main", @"/x\n/selected/linked")) return 2;
        NSData *a = [primary dataUsingEncoding:NSUTF8StringEncoding];
        NSData *b = [linked dataUsingEncoding:NSUTF8StringEncoding];
        uint8_t invalid[40];
        memset(invalid, '0', sizeof(invalid));
        if (folderReview(a.bytes, a.length, b.bytes, b.length, invalid, second)) return 3;
        invalid[0] = 'A';
        if (folderReview(a.bytes, a.length, b.bytes, b.length, first, invalid) ||
            folderReview(a.bytes, a.length, b.bytes, b.length, first, first)) return 4;

        NSAlert *alert = example(primary, linked);
        if (!alert || alert.window.isVisible || alert.window.sheetParent || alert.buttons.count != 2) return 5;
        SGPracticeFolders *body = (SGPracticeFolders *)alert.accessoryView;
        NSButton *cancel = alert.buttons.firstObject;
        NSButton *read = alert.buttons.lastObject;
        if (![cancel.title isEqualToString:@"Cancel"] || ![cancel.keyEquivalent isEqualToString:@"\r"] ||
            cancel.keyEquivalentModifierMask || read.keyEquivalent.length ||
            alert.window.defaultButtonCell != cancel.cell || alert.window.initialFirstResponder != cancel) return 6;
        if (body.selection || read.enabled || body.selectedPath || body.head.stringValue.length ||
            body.mainButton.state || body.linkedButton.state ||
            ![body.mainButton.title isEqualToString:@"main-parent/main"] ||
            ![body.linkedButton.title isEqualToString:@"selected/linked"]) return 7;

        SGFolderCounter *counter = [SGFolderCounter new];
        cancel.target = read.target = counter;
        cancel.action = @selector(cancel:);
        read.action = @selector(accept:);
        [read performClick:nil];
        if (counter.accepted) return 8;
        for (unsigned step = 0; step < 3; ++step) {
            BOOL isLinked = step == 1;
            NSButton *choice = isLinked ? body.linkedButton : body.mainButton;
            [choice performClick:nil];
            if (body.mainButton.state != !isLinked || body.linkedButton.state != isLinked ||
                !read.enabled || body.selection != (isLinked ? 2 : 1)) return 9;
            if (![body.selectedPath isEqualToData:isLinked ? b : a] ||
                ![body.branch.stringValue isEqualToString:isLinked ? @"Linked · branch topic" : @"Main · branch main"] ||
                ![read.title isEqualToString:isLinked ? @"Read Linked Only" : @"Read Main Only"]) return 10;
            NSString *expected = [NSString stringWithFormat:@"HEAD  %s", isLinked ? second : first];
            if (![body.head.stringValue isEqualToString:expected]) return 11;

            // Exercise the component's responder chain in memory, with no
            // attached sheet, posted event, global keyboard or read action.
            if (![alert.window performKeyEquivalent:key(53, @"\033")] ||
                ![alert.window performKeyEquivalent:key(36, @"\r")] ||
                ![alert.window performKeyEquivalent:key(76, @"\003")]) return 12;
            if (counter.cancelled != (step + 1) * 3 || counter.accepted || alert.window.isVisible) return 13;
        }
        [read performClick:nil];
        if (counter.accepted != 1 || app.isActive || alert.window.isVisible) return 14;
        // A URL for the other registered choice is still the wrong URL.
        body.urls = @[body.urls[1], body.urls[0]];
        if (body.selectedPath) return 15;
        puts("Two exact folder URLs, no initial choice, Main/Linked/Main, Escape/Return/Enter cancel");
        return 0;
    }
}
