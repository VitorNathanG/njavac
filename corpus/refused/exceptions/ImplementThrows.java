interface Task {
    void run() throws java.io.IOException;
}

public class ImplementThrows implements Task {
    public void run() throws Exception { // error: NJS0001
    }
}
