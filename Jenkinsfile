// Declarative pipeline mirroring the GitHub Actions checks.
// Requires a Jenkins controller with Docker + Python/C++ agents; image push
// uses a Jenkins credential id, never a hardcoded secret.
pipeline {
  agent any
  options { timestamps(); timeout(time: 30, unit: 'MINUTES') }
  environment { IMAGE_PREFIX = 'computeforge' }
  stages {
    stage('Validate infra') {
      steps { sh 'python3 scripts/validate-infra.py' }
    }
    stage('Quant tests') {
      steps {
        sh 'g++ -std=c++20 -O2 -I quant-engine/include quant-engine/src/black_scholes.cpp quant-engine/src/order_book.cpp quant-engine/tests/quant_tests.cpp -o /tmp/quant_tests && /tmp/quant_tests'
      }
    }
    stage('Python tests') {
      steps { sh 'python3 -m pytest services/grpc-python/test_pricing_stub.py -q' }
    }
    stage('Build images') {
      when { branch 'main' }
      steps {
        sh 'docker build -t $IMAGE_PREFIX/api-gateway:$BUILD_NUMBER api-gateway'
        sh 'docker build -t $IMAGE_PREFIX/compute-engine:$BUILD_NUMBER compute-engine'
      }
    }
    stage('Push images') {
      when { branch 'main' }
      steps {
        withCredentials([usernamePassword(credentialsId: 'registry-push',
            usernameVariable: 'REG_USER', passwordVariable: 'REG_PASS')]) {
          sh 'echo "$REG_PASS" | docker login -u "$REG_USER" --password-stdin'
          sh 'docker push $IMAGE_PREFIX/api-gateway:$BUILD_NUMBER'
          sh 'docker push $IMAGE_PREFIX/compute-engine:$BUILD_NUMBER'
        }
      }
    }
  }
  post { always { cleanWs() } }
}
