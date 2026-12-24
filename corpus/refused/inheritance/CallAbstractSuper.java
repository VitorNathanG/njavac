abstract class Base {
    abstract int run();
}

public class CallAbstractSuper extends Base {
    int run() {
        return super.run(); // error: NJS0001
    }
}
