class Failure extends Exception {
}

public class ThrowSuperclass {
    static void run() throws Failure {
        throw new Exception(); // error: NJS0001
    }
}
