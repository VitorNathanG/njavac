interface Task {
    void run();
}

class Base {
    public void run() throws Exception {
    }
}

public class InheritThrows extends Base implements Task { // error: NJS0001
}
