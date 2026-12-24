class Base {
    void run() {
    }
}

public class OverrideThrows extends Base {
    void run() throws Exception { // error: NJS0001
    }
}
