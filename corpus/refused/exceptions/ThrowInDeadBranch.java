public class ThrowInDeadBranch {
    static void run() {
        if (false) {
            throw new Exception(); // error: NJS0001
        }
    }
}
