public class FieldInThisCall {
    int x;

    FieldInThisCall(int y) {
    }

    FieldInThisCall() {
        this(x); // error: NJS0001
    }
}
