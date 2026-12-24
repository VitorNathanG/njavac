class Base {
    final void run() {
    }
}

public class OverrideFinal extends Base {
    void run() { // error: NJS0001
    }
}
