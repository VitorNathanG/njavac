public class CallThis {
    CallThis() throws Exception {
    }

    CallThis(int a) {
        this(); // error: NJS0001
    }
}
