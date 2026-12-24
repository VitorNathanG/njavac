class Base {
    static void run() {
    }
}

public class OverrideStatic extends Base {
    void run() { // error: NJS0001
    }
}
