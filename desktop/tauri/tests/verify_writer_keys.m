// Build as an ordinary command-line tool with activation prohibited.
// No sheet, global event source, system input, Git or live writer is used.
#import "../native/WriterConsent.m"

@interface SGDecisionCounter : NSObject
@property(nonatomic) NSUInteger cancellations;
@property(nonatomic) NSUInteger approvals;
@end

@implementation SGDecisionCounter
- (void)cancelled:(id)sender { self.cancellations++; }
- (void)approved:(id)sender { self.approvals++; }
@end

static NSEvent *key(unsigned short code, NSString *characters) {
    return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint
                      modifierFlags:0 timestamp:0 windowNumber:0 context:nil
                         characters:characters charactersIgnoringModifiers:characters
                          isARepeat:NO keyCode:code];
}

int main(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        if (app.activationPolicy != NSApplicationActivationPolicyProhibited || app.isActive) return 1;
        NSArray *names = @[@"Stage", @"Continue…", @"Replace and Stage", @"Commit Locally"];
        NSString *sample = @"Synthetic Atlas\nMode   100644\n한글 <review>";
        for (int q = 1; q <= 4; ++q) {
            NSAlert *a = reviewAlert(q, sample);
            if (!a || a.window.isVisible || a.window.sheetParent || a.buttons.count != 2) return 10 + q;
            NSButton *cancel = a.buttons.firstObject;
            NSButton *action = a.buttons.lastObject;
            if (![cancel.title isEqualToString:@"Cancel"] || ![action.title isEqualToString:names[q-1]]) return 20 + q;
            if (action.keyEquivalent.length || ![cancel.keyEquivalent isEqualToString:@"\r"]
                || cancel.keyEquivalentModifierMask) return 30 + q;
            if (a.window.defaultButtonCell != cancel.cell || a.window.initialFirstResponder != cancel) return 40 + q;
            SGWriterReview *body = (SGWriterReview *)a.accessoryView;
            NSTextView *text = (NSTextView *)body.documentView;
            if (!body.hasVerticalScroller || text.isEditable || ![text.string isEqualToString:sample]) return 50 + q;

            // Exercise just the in-memory responder tree with a counting
            // target. These events never enter an application event queue.
            SGDecisionCounter *counter = [SGDecisionCounter new];
            cancel.target = action.target = counter;
            cancel.action = @selector(cancelled:);
            action.action = @selector(approved:);
            if (![a.window performKeyEquivalent:key(53, @"\033")] || counter.cancellations != 1) return 60 + q;
            if (![a.window performKeyEquivalent:key(36, @"\r")] || counter.cancellations != 2) return 70 + q;
            if (counter.approvals || app.isActive || a.window.isVisible) return 80 + q;
            printf("Question %d: Cancel first, Escape and Return cancelled, no approval\n", q);
        }
        if (reviewAlert(0, sample) || reviewAlert(5, sample)) return 90;
        return 0;
    }
}
