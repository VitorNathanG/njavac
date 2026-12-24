class Base {
    static int run() {
        return 1;
    }
}

public class HideThrows extends Base {
    static int run() throws Exception { // error: NJS0001
        return 2;
    }
}
