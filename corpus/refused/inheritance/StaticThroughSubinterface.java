interface Base {
    static void run() {
    }
}

interface Sub extends Base {
}

public class StaticThroughSubinterface {
    void start() {
        Sub.run(); // error: NJS0001
    }
}
