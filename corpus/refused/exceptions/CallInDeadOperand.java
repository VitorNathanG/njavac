public class CallInDeadOperand {
    static int read() throws Exception {
        return 1;
    }

    static int run() {
        return true ? 1 : read(); // error: NJS0001
    }
}
