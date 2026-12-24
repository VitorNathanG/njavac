interface Far {
    default void run() {
    }
}

interface Near extends Far {
}

public class SuperOfDistantInterface implements Near {
    public void run() {
        Far.super.run(); // error: NJS0001
    }
}
